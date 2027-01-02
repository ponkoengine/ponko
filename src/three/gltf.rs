//! Loading glTF 2.0 files (`.glb`, or `.gltf` with its buffers and images
//! next to it) into one [`MeshData`] with a part per material.
//!
//! Every mesh in the file's default scene is placed where its node puts it
//! and merged, so a file is one [`Mesh`](crate::render::Mesh): a tree, a house, a
//! car. A file with skins keeps its nodes as the joints of a skeleton:
//! skinned meshes stay in the space they were bound in, and other meshes
//! follow their node rigidly. Animation clips retain local joint tracks.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::OrmMaps;
use glam::{Mat3, Mat4, Quat, Vec2, Vec3};

use super::gltf_ext::{self, ModelCamera, UvMapping};
use super::gltf_levels;
use super::gltf_motion::{FileMotion, NodeShapes, NodeSkin, shape_track};
use super::{Blend, MeshData, MorphTarget, SkeletonJoint, Transform3D};
use super::{ModelLight, to_srgb};
use crate::assets::beside;
use crate::color::Color;
use crate::import::ModelSettings;

/// A loaded file, before it goes to the GPU.
pub(crate) struct Loaded {
    pub data: MeshData,
    /// Index ranges of `data`, each with its material (an index into `materials`).
    pub parts: Vec<(Range<u32>, usize)>,
    pub materials: Vec<LoadedMaterial>,
    /// The materials' images: width, height, RGBA8 pixels (none when the
    /// image is in `blocks`).
    pub images: Vec<Image>,
    /// Each image that stays in a GPU block format (a KTX2 image the GPU
    /// samples), uploaded as it is instead of its RGBA8.
    pub blocks: Vec<Option<Blocks>>,
    /// Where each image came from, when that's files (asset names, or
    /// `orm:` plus two of them for a merged image), so files sharing an
    /// image upload it once. One the caller said it has is left empty.
    pub image_sources: Vec<Option<String>>,
    /// With skins: the file's nodes as joints, and what `data.joints`
    /// index (each slot's joint and inverse bind matrix).
    pub skin: Option<LoadedSkin>,
    pub clips: Vec<super::AnimationClip>,
    /// Per clip: the material values it animates (`KHR_animation_pointer`),
    /// by material index, for the caller to resolve to the materials it
    /// makes ([`AnimationClip::with_property_tracks`](super::AnimationClip::with_property_tracks)).
    pub clip_materials: Vec<Vec<(usize, super::MaterialProperty, super::AnimationTrack)>>,
    /// What the file says of each material a clip animates beyond its
    /// description (by material index).
    pub material_factors: Vec<(usize, super::animated_material::MaterialFactors)>,
    /// The weights `data.morph_targets` show by default (glTF's mesh
    /// weights), one per target.
    pub morph_defaults: Vec<f32>,
    /// Lights (`KHR_lights_punctual`) and cameras its scene places.
    pub lights: Vec<ModelLight>,
    pub cameras: Vec<ModelCamera>,
    /// The levels of detail `ponko cook` made of it
    /// ([`gltf_ext::MESH_LEVELS`]), cheapest last: empty when it has none.
    pub levels: Vec<LoadedLevel>,
    /// The files its buffers were read from, by name: hot reload watches
    /// them with the file.
    pub files: Vec<String>,
    /// What loading it left out (optional extensions it doesn't read, and
    /// the like), each already reported.
    #[cfg_attr(not(test), expect(dead_code, reason = "reported as the file loads; tests read them"))]
    pub warnings: Vec<String>,
}

/// One level of detail of a [`Loaded`] file: triangles of its corners.
pub(crate) struct LoadedLevel {
    /// Into [`Loaded::data`]'s corners.
    pub indices: Vec<u32>,
    /// Index ranges of `indices`, each with its material, as
    /// [`Loaded::parts`].
    pub parts: Vec<(Range<u32>, usize)>,
    /// How far its surface is from the full mesh's at most, in the file's
    /// space (the scene's node scales applied).
    pub error: f32,
}

pub(crate) struct LoadedSkin {
    pub joints: std::sync::Arc<[SkeletonJoint]>,
    pub slots: Vec<u16>,
    pub inverse_binds: Vec<Mat4>,
}

/// The joints of a file with skins while its meshes are read: every node
/// of the scene, parents first.
struct Rig {
    joints: Vec<SkeletonJoint>,
    /// Joint index of each node of the file (`u16::MAX`: not in the scene).
    of_node: Vec<u16>,
    /// Each joint's matrix at rest, in the file's space.
    rest: Vec<Mat4>,
    /// The slots so far: joint and inverse bind matrix.
    slots: Vec<(u16, Mat4)>,
}

impl Rig {
    fn new(gltf: &gltf::Document, json: &serde_json::Value, scene: &gltf::Scene, name: &str) -> Result<Self, String> {
        let mut rig = Self {
            joints: Vec::new(),
            of_node: vec![u16::MAX; gltf.nodes().len()],
            rest: Vec::new(),
            slots: Vec::new(),
        };
        let mut stack: Vec<(gltf::Node, Option<usize>)> = scene.nodes().map(|n| (n, None)).collect();
        stack.reverse();
        while let Some((node, parent)) = stack.pop() {
            if rig.joints.len() >= usize::from(u16::MAX) {
                return Err(format!("{name}: more than 65535 nodes in a skinned file"));
            }
            let (t, r, s) = node.transform().decomposed();
            let rest = Transform3D {
                position: Vec3::from(t),
                rotation: Quat::from_array(r),
                scale: Vec3::from(s),
            };
            let at = rig.joints.len();
            rig.of_node[node.index()] = at as u16;
            let matrix = Mat4::from_cols_array_2d(&node.transform().matrix());
            rig.rest.push(parent.map_or(matrix, |p| rig.rest[p] * matrix));
            rig.joints.push(
                SkeletonJoint::new(
                    node.name()
                        .map_or_else(|| format!("node {}", node.index()), str::to_string),
                    parent,
                )
                .with_rest(rest)
                .with_visible(gltf_ext::visible(json, node.index())),
            );
            let children: Vec<_> = node.children().collect();
            stack.extend(children.into_iter().rev().map(|c| (c, Some(at))));
        }
        Ok(rig)
    }

    /// The slot of `joint` bound with `inverse_bind`, made if it's new.
    fn slot(&mut self, joint: u16, inverse_bind: Mat4) -> Result<u16, String> {
        if let Some(i) = self.slots.iter().position(|s| *s == (joint, inverse_bind)) {
            return Ok(i as u16);
        }
        if self.slots.len() >= usize::from(u16::MAX) {
            return Err("more than 65535 joint bindings".into());
        }
        self.slots.push((joint, inverse_bind));
        Ok(self.slots.len() as u16 - 1)
    }
}

/// How one primitive's corners get their joints.
enum Binding {
    /// No skins in the file.
    None,
    /// Rigidly on one slot.
    Rigid(u16),
    /// Its skin's joints, as slots.
    Skin(Vec<u16>),
}

/// Width, height and RGBA8 pixels.
pub(crate) type Image = (u32, u32, Vec<u8>);

/// The GPU block formats a model's KTX2 images (`KHR_texture_basisu`) stay
/// in, so they upload as they are, with their mipmaps, never decoded to
/// RGBA8: the GPU's (`Graphics::compressed_formats`). The default (none)
/// decodes every image.
#[cfg(feature = "compressed-textures")]
pub(crate) use crate::compressed::GpuFormats;

/// Without `compressed-textures` every image is decoded.
#[cfg(not(feature = "compressed-textures"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GpuFormats {}

/// An image kept in a GPU block format.
#[cfg(feature = "compressed-textures")]
pub(crate) type Blocks = crate::compressed::CompressedImage;

/// Without `compressed-textures` there are none.
#[cfg(not(feature = "compressed-textures"))]
#[derive(Debug)]
pub(crate) enum Blocks {}

pub(crate) struct LoadedMaterial {
    /// Its name in the file (empty without one).
    pub name: String,
    pub color: Color,
    pub roughness: f32,
    pub metallic: f32,
    pub emissive: Color,
    /// Images, as indices into `Loaded::images`.
    pub image: Option<usize>,
    pub normal_map: Option<usize>,
    pub normal_strength: f32,
    /// Occlusion in red, roughness in green, metalness in blue.
    pub orm_map: Option<usize>,
    pub emissive_map: Option<usize>,
    /// glTF's alpha mode: OPAQUE, MASK (cut out) or BLEND (transparent).
    pub blend: Blend,
    pub double_sided: bool,
    /// The custom shader's values from the material's extras
    /// (`ponko:params`), if it has them (see `material_extras`).
    pub custom: Option<Vec<super::material_extras::Param>>,
    /// The custom shader its extras name (`ponko:shader`), as an asset name.
    pub shader: Option<String>,
    /// `KHR_materials_unlit`.
    pub unlit: bool,
    /// Its layers (glTF's material extensions), without their maps.
    pub layers: super::MaterialLayers,
    /// The layers' maps, as indices into `Loaded::images`, in the shader's
    /// order (`MapKind`).
    pub layer_maps: [Option<usize>; super::MAP_KINDS],
    /// `KHR_texture_transform` of the texture its maps follow.
    pub texture_transform: super::TextureTransform,
    pub texture_transform_overrides: super::TextureTransformOverrides,
    pub orm_maps: OrmMaps,
    /// glTF's `alphaCutoff` (0.5 by default).
    pub alpha_cutoff: f32,
    /// How much rain and snow show on it, 0 or 1: all, but on what moves with
    /// a skeleton, what is seen through and what has a look of its own.
    pub weathering: f32,
    /// How far the wind moves it, as the model's settings say.
    pub sway: f32,
    /// How much light comes through it: as the model's settings say, for what
    /// may be a leaf.
    pub light_through: f32,
}

impl LoadedMaterial {
    /// What a mesh without a material is drawn with.
    fn bare(settings: &ModelSettings) -> Self {
        Self {
            sway: settings.sway.unwrap_or(0.0),
            ..Self::plain()
        }
    }

    fn plain() -> Self {
        Self {
            name: String::new(),
            color: Color::WHITE,
            roughness: 0.6,
            metallic: 0.0,
            emissive: Color::rgb(0.0, 0.0, 0.0),
            image: None,
            normal_map: None,
            normal_strength: 1.0,
            orm_map: None,
            emissive_map: None,
            blend: Blend::Opaque,
            double_sided: false,
            custom: None,
            shader: None,
            unlit: false,
            layers: super::MaterialLayers::NONE,
            layer_maps: [None; super::MAP_KINDS],
            texture_transform: super::TextureTransform::IDENTITY,
            texture_transform_overrides: super::TextureTransformOverrides::default(),
            orm_maps: OrmMaps::Both,
            alpha_cutoff: 0.5,
            weathering: 1.0,
            sway: 0.0,
            light_through: 0.0,
        }
    }
}

/// Parses glTF `bytes`; `read` fetches files it refers to, by asset name.
/// Images from files that `have` says are loaded already aren't read (they
/// come back 0×0, with their source). Every image is decoded to RGBA8;
/// [`load_for`] keeps the ones a GPU samples as they are, and does what is
/// said of the model.
#[cfg(test)]
pub(crate) fn load(
    name: &str,
    bytes: &[u8],
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    have: &dyn Fn(&str) -> bool,
) -> Result<Loaded, String> {
    load_for(name, bytes, read, have, GpuFormats::default(), &Arc::default())
}

/// An image decoded before the parse ([`Parse::with_images`]): its pixels
/// or blocks, and the block formats it was decoded for (`None`: the same
/// for any, as a PNG's are).
pub(crate) type Predecoded = (Image, Option<Blocks>, Option<GpuFormats>);

std::thread_local! {
    /// Images of the file being parsed on this thread that were decoded
    /// before the parse, by image index ([`Parse::with_images`]).
    static DECODED: std::cell::RefCell<HashMap<usize, Predecoded>> = std::cell::RefCell::new(HashMap::new());
}

/// [`load`], with KTX2 images in a block format of `gpu` kept as they are
/// (in [`Loaded::blocks`]).
pub(crate) fn load_for(
    name: &str,
    bytes: &[u8],
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    have: &dyn Fn(&str) -> bool,
    gpu: GpuFormats,
    settings: &Arc<ModelSettings>,
) -> Result<Loaded, String> {
    let mut parse = Parse::new(name, bytes, gpu, settings)?;
    loop {
        if let Some(loaded) = parse.step(read, have, usize::MAX)? {
            return Ok(loaded);
        }
    }
}

/// What a corner of a mesh adds as it is read, for [`Parse::step`]'s
/// bound: its position, normal, texture coordinates and index.
pub(crate) const CORNER_BYTES: usize = 12 + 12 + 8 + 4;

/// [`load_for`] a bounded piece at a time, for a streamed mesh where there
/// are no worker threads: [`Parse::new`] parses the JSON, and each
/// [`Parse::step`] fetches a buffer (or decodes a piece of an inline one),
/// makes the document, checks it, reads its materials, adds a few
/// primitives' triangles, or finishes. `load_for` runs the same steps, so
/// the mesh is the same whichever way it was parsed.
pub(crate) struct Parse {
    name: String,
    gpu: GpuFormats,
    state: ParseState,
    /// Images decoded before the parse, taken by the materials step.
    decoded: HashMap<usize, Predecoded>,
    /// The files read for its buffers so far ([`Loaded::files`]).
    files: Vec<String>,
}

enum ParseState {
    Buffers(Box<gltf_ext::Start>),
    Document(Box<gltf_ext::Start>),
    Checks(Box<gltf_ext::Prepared>),
    Materials(Box<gltf_ext::Prepared>),
    Walk(Box<Walk>),
    Done,
}

/// The node walk of [`Parse`]: every primitive in the scene, placed by
/// its node, grouped by material.
struct Walk {
    prepared: gltf_ext::Prepared,
    materials: Vec<LoadedMaterial>,
    mappings: Vec<UvMapping>,
    images: Vec<Image>,
    blocks: Vec<Option<Blocks>>,
    image_sources: Vec<Option<String>>,
    default_material: usize,
    rig: Option<Rig>,
    by_material: Vec<(usize, MeshData)>,
    /// Every primitive walked, with its levels of detail.
    prims: Vec<gltf_levels::Prim>,
    /// The levels of detail the file authors.
    authored: gltf_levels::Authored,
    /// For each of `by_material`, the sum of its primitives' node scales
    /// and their count: a volume's thickness is in mesh units, and the
    /// node's scale is baked into the merged mesh.
    node_scales: Vec<(f32, u32)>,
    /// Morph targets' default weights, by name.
    defaults: Vec<(String, f32)>,
    lights: Vec<ModelLight>,
    cameras: Vec<ModelCamera>,
    /// Per node: whether a clip animates its visibility, so it loads
    /// even while hidden at rest (its skeleton hides it).
    animated_visibility: Vec<bool>,
    /// Nodes still to visit, by index, with their parents' matrix and the
    /// authored level they are part of.
    stack: Vec<(usize, Mat4, gltf_levels::Tag)>,
    /// The node whose primitives are being added.
    node: Option<NodeWalk>,
}

/// A node with a mesh, part way through its primitives.
struct NodeWalk {
    index: usize,
    /// Its mesh's matrix (only what its settings say when skinned).
    matrix: Mat4,
    /// Its children's parent matrix.
    children: Mat4,
    binding: Binding,
    targets: Vec<String>,
    next_primitive: usize,
    /// The authored level it is part of.
    tag: gltf_levels::Tag,
}

impl Parse {
    /// Starts parsing glTF `bytes`: checks its length and parses its JSON.
    pub(crate) fn new(
        name: &str,
        bytes: &[u8],
        gpu: GpuFormats,
        settings: &Arc<ModelSettings>,
    ) -> Result<Self, String> {
        check_glb_length(name, bytes)?;
        let start = gltf_ext::Start::new(name, bytes, settings)?;
        Ok(Self {
            name: name.to_string(),
            gpu,
            state: ParseState::Buffers(Box::new(start)),
            decoded: HashMap::new(),
            files: Vec::new(),
        })
    }

    /// With some of the file's images decoded already, by image index: a
    /// streamed mesh decodes them a slice at a time first where there are
    /// no worker threads. One decoded for other block formats than an
    /// image is asked for in is decoded again.
    pub(crate) fn with_images(mut self, decoded: HashMap<usize, Predecoded>) -> Self {
        self.decoded = decoded;
        self
    }

    /// The next piece of the parse: the file once it is done. `work` bounds
    /// the bytes a piece that can be split makes: those of an inline buffer
    /// decoded, and of the corners of the primitives added (at
    /// [`CORNER_BYTES`] a corner, and at least one primitive). Files the
    /// file refers to are read with `read`; images in files `have` says
    /// are loaded already aren't read.
    pub(crate) fn step(
        &mut self,
        read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
        have: &dyn Fn(&str) -> bool,
        work: usize,
    ) -> Result<Option<Loaded>, String> {
        let name = self.name.as_str();
        match std::mem::replace(&mut self.state, ParseState::Done) {
            ParseState::Buffers(mut start) => {
                // Four characters of base64 make three bytes.
                let chars = work.saturating_mul(4) / 3;
                let files = &mut self.files;
                let mut read = |file: &str| {
                    let bytes = read(file)?;
                    files.push(file.to_string());
                    Ok(bytes)
                };
                self.state = if start.next_buffer(name, &mut read, chars)? {
                    ParseState::Document(start)
                } else {
                    ParseState::Buffers(start)
                };
            }
            ParseState::Document(start) => {
                self.state = ParseState::Checks(Box::new(start.finish(name)?));
            }
            ParseState::Checks(prepared) => {
                check_accessors(&prepared.document).map_err(|e| format!("{name}: {e}"))?;
                check_node_tree(&prepared.document).map_err(|e| format!("{name}: {e}"))?;
                self.state = ParseState::Materials(prepared);
            }
            ParseState::Materials(prepared) => {
                let decoded = std::mem::take(&mut self.decoded);
                DECODED.with(|d| *d.borrow_mut() = decoded);
                let walk = Walk::new(*prepared, name, have, self.gpu, read);
                DECODED.with(|d| d.borrow_mut().clear());
                self.state = ParseState::Walk(Box::new(walk?));
            }
            ParseState::Walk(mut walk) => {
                if walk.step(name, work / CORNER_BYTES)? {
                    let mut loaded = walk.finish(name)?;
                    loaded.files = std::mem::take(&mut self.files);
                    return Ok(Some(loaded));
                }
                self.state = ParseState::Walk(walk);
            }
            ParseState::Done => return Err(format!("{name} was parsed already")),
        }
        Ok(None)
    }
}

#[cfg(test)]
impl Parse {
    /// Which piece comes next, for tests.
    pub(crate) fn phase(&self) -> &'static str {
        match &self.state {
            ParseState::Buffers(_) => "buffers",
            ParseState::Document(_) => "document",
            ParseState::Checks(_) => "checks",
            ParseState::Materials(_) => "materials",
            ParseState::Walk(_) => "walk",
            ParseState::Done => "done",
        }
    }

    /// Corners added so far by the walk, for tests.
    pub(crate) fn corners(&self) -> usize {
        match &self.state {
            ParseState::Walk(walk) => walk.by_material.iter().map(|(_, d)| d.positions.len()).sum(),
            _ => 0,
        }
    }
}

impl Walk {
    /// Reads the materials and the scene's skeleton, and starts the walk.
    fn new(
        mut prepared: gltf_ext::Prepared,
        name: &str,
        have: &dyn Fn(&str) -> bool,
        gpu: GpuFormats,
        read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Self, String> {
        let FileMaterials {
            materials,
            mappings,
            images,
            blocks,
            image_sources,
        } = read_materials(
            &prepared.document,
            &prepared.buffers,
            &prepared.json,
            &prepared.preferred_image,
            name,
            &prepared.settings,
            (have, gpu),
            read,
            &mut prepared.warnings,
        )?;
        let default_material = materials.len();
        let gltf = &prepared.document;
        let scene = gltf
            .default_scene()
            .or_else(|| gltf.scenes().next())
            .ok_or_else(|| format!("{name}: has no scene"))?;
        let rig = if gltf.skins().len() > 0 || gltf.animations().len() > 0 {
            Some(Rig::new(gltf, &prepared.json, &scene, name)?)
        } else {
            None
        };
        let mut stack: Vec<_> = scene.nodes().map(|n| (n.index(), Mat4::IDENTITY, None)).collect();
        stack.reverse(); // the last is taken first
        let authored = {
            let count = gltf.nodes().len();
            let mut parents = vec![None; count];
            for node in gltf.nodes() {
                for child in node.children() {
                    parents[child.index()] = Some(node.index());
                }
            }
            let meshes: Vec<bool> = gltf.nodes().map(|n| n.mesh().is_some()).collect();
            let roots: Vec<usize> = scene.nodes().map(|n| n.index()).collect();
            gltf_levels::Authored::find(&prepared.json, &roots, &parents, &meshes)
        };
        let mut animated_visibility = vec![false; gltf.nodes().len()];
        if rig.is_some() {
            for channel in &prepared.pointers {
                if let Ok(gltf_ext::PointerTarget::Node(n, gltf_ext::NodeValue::Visible)) =
                    gltf_ext::pointer_target(&prepared.json, &channel.pointer)
                    && let Some(slot) = animated_visibility.get_mut(n)
                {
                    *slot = true;
                }
            }
        }
        Ok(Self {
            prepared,
            materials,
            mappings,
            images,
            blocks,
            image_sources,
            default_material,
            rig,
            by_material: Vec::new(),
            prims: Vec::new(),
            authored,
            node_scales: Vec::new(),
            defaults: Vec::new(),
            lights: Vec::new(),
            cameras: Vec::new(),
            animated_visibility,
            stack,
            node: None,
        })
    }

    /// Adds primitives until about `corners` corners are added (at least
    /// one primitive, when there is one): `true` once every node is done.
    fn step(&mut self, name: &str, corners: usize) -> Result<bool, String> {
        let mut added = 0usize;
        loop {
            if self.node.is_none() {
                let Some((index, parent, tag)) = self.stack.pop() else {
                    return Ok(true);
                };
                self.start_node(index, parent, tag, name)?;
            }
            let Some(node) = self.node.as_mut() else {
                continue;
            };
            let gltf = &self.prepared.document;
            let mesh = gltf
                .nodes()
                .nth(node.index)
                .and_then(|n| n.mesh())
                .ok_or_else(|| format!("{name}: a node's mesh isn't in the file"))?;
            let Some(primitive) = mesh.primitives().nth(node.next_primitive) else {
                let (index, children, tag) = (node.index, node.children, node.tag);
                self.node = None;
                if let Some(n) = gltf.nodes().nth(index) {
                    push_children(&mut self.stack, &n, children, tag);
                }
                continue;
            };
            node.next_primitive += 1;
            if !drawn(primitive.mode()) {
                continue; // lines and points aren't drawn
            }
            // Positions `ponko cook` quantized: back to their size first.
            let matrix = node.matrix * dequantization(&self.prepared.dequantize, &mesh, &primitive);
            let material = primitive.material().index().unwrap_or(self.default_material);
            let at = match self.by_material.iter().position(|(m, _)| *m == material) {
                Some(i) => i,
                None => {
                    self.by_material.push((material, MeshData::default()));
                    self.node_scales.push((0.0, 0));
                    self.by_material.len() - 1
                }
            };
            let part = Part {
                matrix,
                binding: &node.binding,
                targets: &node.targets,
                mapping: self.mappings.get(material).copied().unwrap_or(UvMapping::PLAIN),
            };
            // The volume's scale along its surface: exact for uniform scaling.
            let scales = &mut self.node_scales[at];
            scales.0 += node.matrix.determinant().abs().cbrt();
            scales.1 += 1;
            let out = &mut self.by_material[at].1;
            let before = out.positions.len();
            let first_index = out.indices.len();
            append(out, &primitive, &self.prepared.buffers, &part, name)?;
            let appended = out.positions.len() - before;
            added = added.saturating_add(appended);
            let mut levels = if primitive.mode() == gltf::mesh::Mode::Triangles {
                gltf_ext::mesh_levels(
                    &self.prepared.json,
                    gltf,
                    &self.prepared.buffers,
                    (mesh.index(), primitive.index()),
                    appended,
                    name,
                )?
            } else {
                Vec::new()
            };
            // Into the material's corners, turned as `append` turns
            // mirrored triangles, the errors scaled as the node scales.
            let flips = matrix.determinant() < 0.0;
            let scale = Mat3::from_mat4(node.matrix)
                .to_cols_array_2d()
                .map(|c| Vec3::from(c).length());
            let scale = scale.into_iter().fold(0.0, f32::max);
            for (indices, error) in &mut levels {
                for tri in indices.as_chunks_mut::<3>().0 {
                    *tri = tri.map(|i| i + before as u32);
                    if flips {
                        tri.swap(1, 2);
                    }
                }
                *error *= scale;
            }
            let extent = gltf_levels::extent_of(out.positions[before..].iter().copied());
            let tag = node.tag;
            self.prims.push(gltf_levels::Prim {
                at,
                indices: out.indices[first_index..].to_vec(),
                cooked: levels,
                tag,
                extent,
            });
            // A cheaper authored level isn't part of the full mesh.
            if tag.is_some_and(|t| t.1 > 0) {
                out.indices.truncate(first_index);
            }
            if added >= corners {
                return Ok(false);
            }
        }
    }

    /// Visits node `index`: its lights and cameras, and, if it has a mesh,
    /// its binding and morph targets before its primitives are added. A
    /// node without a mesh puts its children on the stack at once.
    fn start_node(&mut self, index: usize, parent: Mat4, tag: gltf_levels::Tag, name: &str) -> Result<(), String> {
        let gltf = &self.prepared.document;
        let node = gltf
            .nodes()
            .nth(index)
            .ok_or_else(|| format!("{name}: a node isn't in the file"))?;
        if !gltf_ext::visible(&self.prepared.json, index) && !self.animated_visibility[index] {
            return Ok(()); // it and everything under it is hidden for good
        }
        let mut matrix = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        let children = matrix;
        // A level of a group inside another group's level counts as the outer one's.
        let tag = tag.or(self.authored.tag_of[index]);
        // `MSFT_lod`'s cheaper versions stand in this node's place. Not in
        // a file with skins or clips: they aren't joints of its skeleton.
        if self.rig.is_none() && tag == self.authored.tag_of[index] {
            for &(lower, lower_tag) in &self.authored.lower[index] {
                if gltf_ext::visible(&self.prepared.json, lower) {
                    self.stack.push((lower, parent, lower_tag));
                }
            }
        }
        let joint = self
            .rig
            .as_ref()
            .map(|rig| rig.of_node[index])
            .filter(|j| *j != u16::MAX)
            .map(usize::from);
        self.lights.extend(
            gltf_ext::light_of(&self.prepared.json, node.index(), matrix, node.name())
                .map(|light| ModelLight { joint, ..light }),
        );
        self.cameras.extend(gltf_ext::camera_of(&node, matrix));
        let Some(mesh) = node.mesh() else {
            push_children(&mut self.stack, &node, children, tag);
            return Ok(());
        };
        // A skinned mesh is in the space it was bound in, whatever its
        // node, at the size it is given; any other follows its node.
        let buffers = &self.prepared.buffers;
        let binding = match (&mut self.rig, node.skin()) {
            (None, _) => Binding::None,
            (Some(rig), Some(skin)) => {
                matrix = self.prepared.settings.placed();
                let from_placed = matrix.inverse();
                let reader = skin.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
                let inverse: Vec<Mat4> = reader
                    .read_inverse_bind_matrices()
                    .map(|m| m.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                    .unwrap_or_default();
                let mut slots = Vec::new();
                for (i, joint) in skin.joints().enumerate() {
                    let j = rig.of_node[joint.index()];
                    if j == u16::MAX {
                        return Err(format!("{name}: a skin's joint isn't in the scene"));
                    }
                    let ib = inverse.get(i).copied().unwrap_or(Mat4::IDENTITY);
                    slots.push(rig.slot(j, ib * from_placed).map_err(|e| format!("{name}: {e}"))?);
                }
                Binding::Skin(slots)
            }
            (Some(rig), None) => {
                let j = rig.of_node[node.index()];
                let ib = rig.rest[usize::from(j)].inverse();
                Binding::Rigid(rig.slot(j, ib).map_err(|e| format!("{name}: {e}"))?)
            }
        };
        let targets = target_names(&mesh);
        for (k, target) in targets.iter().enumerate() {
            if !self.defaults.iter().any(|(n, _)| n == target) {
                let weight = node
                    .weights()
                    .or_else(|| mesh.weights())
                    .and_then(|w| w.get(k))
                    .copied()
                    .unwrap_or(0.0);
                self.defaults.push((target.clone(), weight));
            }
        }
        self.node = Some(NodeWalk {
            index,
            matrix,
            children,
            binding,
            targets,
            next_primitive: 0,
            tag,
        });
        Ok(())
    }

    /// Merges the parts, reads morph frames and clips: the loaded file.
    fn finish(self, name: &str) -> Result<Loaded, String> {
        let Self {
            prepared,
            mut materials,
            images,
            blocks,
            image_sources,
            default_material,
            rig,
            by_material,
            prims,
            authored,
            node_scales,
            defaults,
            lights,
            cameras,
            ..
        } = self;
        let gltf_ext::Prepared {
            document: gltf,
            buffers,
            json,
            pointers,
            mut warnings,
            settings,
            ..
        } = prepared;
        if by_material.is_empty() {
            return Err(format!("{name}: has no triangles"));
        }
        if by_material.iter().any(|(m, _)| *m == default_material) {
            materials.push(LoadedMaterial::bare(&settings));
        }
        // Volume thickness from the material's mesh units to the merged
        // mesh's (the average node scale where nodes of different sizes
        // share the material).
        for ((m, _), (sum, count)) in by_material.iter().zip(&node_scales) {
            if let Some(material) = materials.get_mut(*m).filter(|_| *count > 0) {
                material.layers.transmission.thickness *= sum / *count as f32;
            }
        }

        let levels = gltf_levels::plan(&by_material, &prims, &authored.groups);
        drop(prims);
        let (mut data, mut parts) = merge_by_material(by_material);
        // A material only cheaper authored levels use draws nothing in the full mesh.
        parts.retain(|(range, _)| !range.is_empty());
        // Importer-authored in-between frames are ordinary glTF targets plus
        // a channel mapping in mesh extras. Resolve indices after name merging.
        for mesh in gltf.meshes() {
            let names = target_names(&mesh);
            let extras = mesh
                .extras()
                .as_ref()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw.get()).ok());
            if let Some(frames) = extras
                .as_ref()
                .and_then(|v| v.get("ponkoMorphFrames"))
                .and_then(|v| v.as_array())
            {
                for f in frames {
                    let parse = || -> Option<super::MorphFrame> {
                        let channel = names.get(f["channel"].as_u64()? as usize)?;
                        let target = names.get(f["target"].as_u64()? as usize)?;
                        Some(super::MorphFrame {
                            channel: data.morph_targets.iter().position(|t| t.name == *channel)?,
                            target: data.morph_targets.iter().position(|t| t.name == *target)?,
                            weight: f["weight"].as_f64()? as f32,
                        })
                    };
                    let frame = parse().ok_or("invalid morph frame extras")?;
                    if !data.morph_frames.contains(&frame) {
                        data.morph_frames.push(frame);
                    }
                }
            }
        }
        data.problem().map_err(|e| format!("{name}: {e}"))?;
        let morph_defaults = data
            .morph_targets
            .iter()
            .map(|t| defaults.iter().find(|(n, _)| *n == t.name).map_or(0.0, |d| d.1))
            .collect();
        let (clips, clip_materials) = match &rig {
            Some(rig) => {
                let pointers = Pointers {
                    json: &json,
                    channels: &pointers,
                };
                read_clips(
                    &gltf,
                    &buffers,
                    rig,
                    Some(&data),
                    &pointers,
                    (name, &mut warnings),
                    &settings,
                )?
            }
            None => (Vec::new(), Vec::new()),
        };
        let mut animated: Vec<usize> = clip_materials.iter().flatten().map(|(m, _, _)| *m).collect();
        animated.sort_unstable();
        animated.dedup();
        let material_factors = animated
            .into_iter()
            .map(|m| (m, gltf_ext::material_factors(&json, m)))
            .collect();
        let skin = rig.map(|rig| LoadedSkin {
            joints: clips
                .first()
                .map_or_else(|| rig.joints.into(), |c| c.source_joints().clone()),
            slots: rig.slots.iter().map(|s| s.0).collect(),
            inverse_binds: rig.slots.iter().map(|s| s.1).collect(),
        });
        for warning in &warnings {
            gltf_ext::warn(warning);
        }
        Ok(Loaded {
            data,
            parts,
            materials,
            images,
            blocks,
            image_sources,
            skin,
            clips,
            clip_materials,
            material_factors,
            morph_defaults,
            lights,
            cameras,
            levels,
            files: Vec::new(),
            warnings,
        })
    }
}

/// One node of a file's scene, read on its own by [`load_nodes`].
pub(crate) struct LoadedNode {
    /// Its name in the file.
    pub name: Option<String>,
    /// Its parent, as an index into [`LoadedNodes::nodes`] (parents come
    /// before their children).
    pub parent: Option<usize>,
    /// Where it is in its parent's space.
    pub local: Transform3D,
    /// Its `extras`, as the file has them (any JSON).
    pub extras: Option<serde_json::Value>,
    /// Its own mesh in its own space (children's meshes are theirs), each
    /// part with its material; `None` without triangles. A node its
    /// parents slant has the slant in its corners ([`skew`]).
    pub mesh: Option<NodeMesh>,
    /// Its light (`KHR_lights_punctual`), relative to the node.
    pub light: Option<ModelLight>,
    /// An earlier node (an index into [`LoadedNodes::nodes`]) with the
    /// same mesh: the file's same glTF mesh, with the same morph weights
    /// and slant
    /// (never for a skinned node: each has a skeleton of its own).
    /// Its [`mesh`](Self::mesh) is a copy of that node's, so one uploaded
    /// mesh serves both.
    pub same_mesh_as: Option<usize>,
}

/// The mesh of one node, from [`load_nodes`].
pub(crate) struct NodeMesh {
    /// Its corners and triangles; nodes of one glTF mesh hold the same.
    pub data: Arc<MeshData>,
    /// Index ranges of `data`, each with its material (an index into
    /// [`LoadedNodes::materials`]).
    pub parts: Vec<(Range<u32>, usize)>,
    /// Its morph targets' default weights.
    pub morph_defaults: Vec<f32>,
    /// The slant that is in `data` ([`skew`]); the identity without one.
    pub skew: Mat4,
}

/// A file read node by node, by [`load_nodes`].
pub(crate) struct LoadedNodes {
    /// Every node of the file's default scene: depth first, parents first,
    /// children in the file's order.
    pub nodes: Vec<LoadedNode>,
    pub materials: Vec<LoadedMaterial>,
    pub images: Vec<Image>,
    pub blocks: Vec<Option<Blocks>>,
    pub image_sources: Vec<Option<String>>,
    /// The files its buffers were read from, each with its
    /// [`fingerprint`].
    pub files: Vec<(String, Fingerprint)>,
    /// Its animations and the skeletons of its skinned nodes.
    pub motion: FileMotion,
    /// What it holds that a scene has no place for, for people.
    pub left_out: Vec<String>,
}

/// A file's length and a hash of its bytes: whether it changed.
pub(crate) type Fingerprint = (usize, u64);

/// The [`Fingerprint`] of `bytes`.
pub(crate) fn fingerprint(bytes: &[u8]) -> Fingerprint {
    use std::hash::Hasher;
    let mut hash = std::hash::DefaultHasher::new();
    hash.write(bytes);
    (bytes.len(), hash.finish())
}

/// The nodes of a file as [`load_nodes`] read them, kept to spawn the file
/// again without parsing it while it is unchanged (see
/// [`unchanged`](Self::unchanged)). It keeps no images or materials, and
/// of each glTF mesh only its corners and triangles, once: enough to fit
/// colliders and size level-of-detail groups, not to upload meshes.
pub(crate) struct ReadNodes {
    pub nodes: Vec<LoadedNode>,
    /// The file's own fingerprint.
    file: Fingerprint,
    /// The files its buffers came from, by name, with their fingerprints.
    files: Vec<(String, Fingerprint)>,
    /// Where its images came from ([`LoadedNodes::image_sources`]).
    pub image_sources: Vec<Option<String>>,
    /// The names of its materials: what its collision meshes are made of.
    #[cfg(feature = "physics3d")]
    pub made_of: Vec<crate::collision::SurfaceId>,
    /// Its animations: every scene of the file plays these.
    pub motion: Arc<FileMotion>,
    /// As [`LoadedNodes::left_out`].
    pub left_out: Vec<String>,
    /// What was said of it.
    settings: Arc<ModelSettings>,
}

/// The names of `materials`, as surfaces.
#[cfg(feature = "physics3d")]
pub(crate) fn material_names(materials: &[LoadedMaterial]) -> Vec<crate::collision::SurfaceId> {
    materials.iter().map(|m| m.name.as_str().into()).collect()
}

impl ReadNodes {
    /// What to keep of `loaded`, read from `bytes`.
    pub(crate) fn keep(loaded: LoadedNodes, bytes: &[u8], settings: Arc<ModelSettings>) -> Self {
        let mut corners: HashMap<usize, Arc<MeshData>> = HashMap::new();
        let mut nodes = loaded.nodes;
        for (i, node) in nodes.iter_mut().enumerate() {
            let same_mesh_as = node.same_mesh_as;
            let Some(mesh) = &mut node.mesh else { continue };
            mesh.data = match same_mesh_as.and_then(|first| corners.get(&first)) {
                Some(first) => Arc::clone(first),
                None => {
                    let kept = Arc::new(MeshData {
                        positions: mesh.data.positions.clone(),
                        indices: mesh.data.indices.clone(),
                        ..MeshData::default()
                    });
                    corners.insert(i, Arc::clone(&kept));
                    kept
                }
            };
        }
        Self {
            nodes,
            #[cfg(feature = "physics3d")]
            made_of: material_names(&loaded.materials),
            file: fingerprint(bytes),
            files: loaded.files,
            image_sources: loaded.image_sources,
            motion: Arc::new(loaded.motion),
            left_out: loaded.left_out,
            settings,
        }
    }

    /// The names of the files its buffers came from.
    pub(crate) fn buffer_files(&self) -> Vec<String> {
        self.files.iter().map(|(name, _)| name.clone()).collect()
    }

    /// Whether the file, now `bytes`, and the files of its buffers (read
    /// with `read`) are as they were read.
    pub(crate) fn unchanged(
        &self,
        bytes: &[u8],
        read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
        settings: &ModelSettings,
    ) -> bool {
        self.file == fingerprint(bytes)
            && *self.settings == *settings
            && self
                .files
                .iter()
                .all(|(name, was)| read(name).is_ok_and(|now| fingerprint(&now) == *was))
    }
}

/// What nodes that share a mesh have in common: the glTF mesh, the node's
/// own morph weights and its slant ([`skew`]), bit for bit.
type SameMesh = (usize, Option<Vec<u32>>, [u32; 16]);

/// Parses glTF `bytes` as [`load`] does, but keeps every node of the
/// default scene apart: its place in the tree, its transform, its extras
/// and its own mesh in its own space, instead of one merged mesh.
/// A skinned mesh keeps its corners as they were bound; its joints are the
/// slots of its node's skeleton in [`LoadedNodes::motion`]. KTX2 images
/// in a block format of `gpu` are kept as they are, as in [`load_for`].
pub(crate) fn load_nodes(
    name: &str,
    bytes: &[u8],
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    have: &dyn Fn(&str) -> bool,
    gpu: GpuFormats,
    settings: &Arc<ModelSettings>,
) -> Result<LoadedNodes, String> {
    check_glb_length(name, bytes)?;
    let mut files = Vec::new();
    let gltf_ext::Prepared {
        document: gltf,
        buffers,
        json,
        preferred_image,
        dequantize,
        pointers,
        mut warnings,
        ..
    } = {
        let mut fetch = |file: &str| {
            let bytes = read(file)?;
            files.push((file.to_string(), fingerprint(&bytes)));
            Ok(bytes)
        };
        gltf_ext::prepare(name, bytes, &mut fetch, settings)?
    };
    check_accessors(&gltf).map_err(|e| format!("{name}: {e}"))?;
    check_node_tree(&gltf).map_err(|e| format!("{name}: {e}"))?;
    let FileMaterials {
        mut materials,
        mappings,
        images,
        blocks,
        image_sources,
    } = read_materials(
        &gltf,
        &buffers,
        &json,
        &preferred_image,
        name,
        settings,
        (have, gpu),
        read,
        &mut warnings,
    )?;
    let default_material = materials.len();
    let mut uses_default = false;
    let scene = gltf
        .default_scene()
        .or_else(|| gltf.scenes().next())
        .ok_or_else(|| format!("{name}: has no scene"))?;
    let mut nodes: Vec<LoadedNode> = Vec::new();
    // The first node of each glTF mesh (with its node's own morph weights,
    // which override the mesh's): later nodes copy its mesh.
    let mut first_of_mesh: HashMap<SameMesh, usize> = HashMap::new();
    // Where each node is in the scene: as the file says, and as its
    // entity's Transform will have it.
    let mut placed: Vec<(Mat4, Transform3D)> = Vec::new();
    // Each node's index in the file.
    let mut indices: Vec<usize> = Vec::new();
    let mut undrawn = 0;
    // Each node with its parent, and whether it is hidden
    // (`KHR_node_visibility`, here or above): a hidden node keeps its place
    // in the tree, without its mesh and light.
    let mut stack: Vec<(gltf::Node, Option<usize>, bool)> = scene.nodes().map(|n| (n, None, false)).collect();
    stack.reverse();
    while let Some((node, parent, hidden_above)) = stack.pop() {
        let hidden = hidden_above || !gltf_ext::visible(&json, node.index());
        let (t, r, s) = node.transform().decomposed();
        let local = Transform3D {
            position: Vec3::from(t),
            rotation: Quat::from_array(r).normalize(),
            scale: Vec3::from(s),
        };
        let matrix = Mat4::from_cols_array_2d(&node.transform().matrix());
        let (exact, world) = match parent {
            Some(p) => (placed[p].0 * matrix, crate::attach::compose3d(&placed[p].1, &local)),
            None => (matrix, local),
        };
        placed.push((exact, world));
        let skew = skew(exact, &world);
        let extras = node
            .extras()
            .as_ref()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw.get()).ok());
        let mut mesh = None;
        let mut same_mesh_as = None;
        let key = node.mesh().filter(|_| !hidden).map(|m| {
            (
                m.index(),
                node.weights().map(|w| w.iter().map(|x| x.to_bits()).collect()),
                skew.to_cols_array().map(f32::to_bits),
            )
        });
        let key = key.filter(|_| node.skin().is_none());
        if let Some(&first) = key.as_ref().and_then(|k| first_of_mesh.get(k)) {
            mesh = nodes[first].mesh.as_ref().map(|m| NodeMesh {
                data: Arc::clone(&m.data),
                parts: m.parts.clone(),
                morph_defaults: m.morph_defaults.clone(),
                skew: m.skew,
            });
            same_mesh_as = mesh.as_ref().map(|_| first);
        } else if let Some(m) = node.mesh().filter(|_| !hidden) {
            let targets = target_names(&m);
            // A skin's joints put its corners where they go.
            let (binding, skew) = match node.skin() {
                Some(skin) => (
                    Binding::Skin((0..skin.joints().count()).map(|i| i as u16).collect()),
                    Mat4::IDENTITY,
                ),
                None => (Binding::None, skew),
            };
            let mut by_material: Vec<(usize, MeshData)> = Vec::new();
            for primitive in m.primitives() {
                if !drawn(primitive.mode()) {
                    undrawn += 1;
                    continue;
                }
                let material = primitive.material().index().unwrap_or(default_material);
                uses_default |= material == default_material;
                let at = match by_material.iter().position(|(mat, _)| *mat == material) {
                    Some(i) => i,
                    None => {
                        by_material.push((material, MeshData::default()));
                        by_material.len() - 1
                    }
                };
                let part = Part {
                    matrix: skew * dequantization(&dequantize, &m, &primitive),
                    binding: &binding,
                    targets: &targets,
                    mapping: mappings.get(material).copied().unwrap_or(UvMapping::PLAIN),
                };
                append(&mut by_material[at].1, &primitive, &buffers, &part, name)?;
            }
            if !by_material.is_empty() {
                let (data, parts) = merge_by_material(by_material);
                let label = node.name().unwrap_or("a node");
                data.problem().map_err(|e| format!("{name}: {label}: {e}"))?;
                let weights = node.weights().or_else(|| m.weights());
                let morph_defaults = data
                    .morph_targets
                    .iter()
                    .map(|t| {
                        let k = targets.iter().position(|n| *n == t.name);
                        k.and_then(|k| weights.and_then(|w| w.get(k))).copied().unwrap_or(0.0)
                    })
                    .collect();
                mesh = Some(NodeMesh {
                    data: Arc::new(data),
                    parts,
                    morph_defaults,
                    skew,
                });
            }
        }
        nodes.push(LoadedNode {
            name: node.name().map(str::to_string),
            parent,
            local,
            extras,
            mesh,
            light: gltf_ext::light_of(&json, node.index(), Mat4::IDENTITY, node.name()).filter(|_| !hidden),
            same_mesh_as,
        });
        indices.push(node.index());
        let at = nodes.len() - 1;
        if let Some(key) = key {
            first_of_mesh.entry(key).or_insert(at);
        }
        let children: Vec<_> = node.children().collect();
        stack.extend(children.into_iter().rev().map(|c| (c, Some(at), hidden)));
    }
    if uses_default {
        materials.push(LoadedMaterial::bare(settings));
    }
    let pointers = Pointers {
        json: &json,
        channels: &pointers,
    };
    let mut left_out = left_out_of_scenes(&gltf, &pointers, &indices);
    if undrawn > 0 {
        left_out.push(some(undrawn, "part", "parts") + " of meshes made of lines or points");
    }
    let motion = node_motion(
        (&gltf, &buffers, &scene),
        &pointers,
        &nodes,
        &indices,
        (name, &mut warnings),
        settings,
    )?;
    for warning in &warnings {
        gltf_ext::warn(warning);
    }
    Ok(LoadedNodes {
        nodes,
        materials,
        images,
        blocks,
        image_sources,
        files,
        motion,
        left_out,
    })
}

/// What a node's mesh needs on top of its entity's Transform, `world`, to
/// be where the file puts it, `exact`: a parent scaled differently per axis
/// slants a turned child, and a Transform holds no slant. The identity for
/// a node a Transform can place, so nodes of one mesh go on sharing it.
fn skew(exact: Mat4, world: &Transform3D) -> Mat4 {
    let from_world = world.matrix().inverse();
    let skew = from_world * exact;
    let upright = Mat3::from_mat4(skew).abs_diff_eq(Mat3::IDENTITY, 0.005);
    if upright || !skew.is_finite() {
        Mat4::IDENTITY
    } else {
        skew
    }
}

/// `n` of something.
fn some(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a file holds that scenes don't use, for one line to people: the
/// scene's nodes are the file's `indices`.
fn left_out_of_scenes(gltf: &gltf::Document, pointers: &Pointers<'_>, indices: &[usize]) -> Vec<String> {
    let mut out = Vec::new();
    let count =
        |has: &dyn Fn(&gltf::Node) -> bool| gltf.nodes().filter(|n| has(n) && indices.contains(&n.index())).count();
    let cameras = count(&|n| n.camera().is_some());
    if cameras > 0 {
        out.push(some(cameras, "camera", "cameras") + " (read them with load_cameras)");
    }
    let lods = count(&|n| gltf_ext::extension(&pointers.json["nodes"][n.index()], "MSFT_lod").is_some());
    if lods > 0 {
        out.push(format!(
            "the MSFT_lod levels of {} (make a group with ponko:lod)",
            some(lods, "node", "nodes")
        ));
    }
    let clips_with = |wanted: &dyn Fn(&gltf_ext::PointerTarget) -> bool| {
        let mut clips: Vec<usize> = pointers
            .channels
            .iter()
            .filter(|c| gltf_ext::pointer_target(pointers.json, &c.pointer).is_ok_and(|t| wanted(&t)))
            .map(|c| c.animation)
            .collect();
        clips.dedup();
        clips.len()
    };
    let materials = clips_with(&|t| matches!(t, gltf_ext::PointerTarget::Material(..)));
    if materials > 0 {
        out.push(format!(
            "the materials that {} animate",
            some(materials, "clip", "clips")
        ));
    }
    let hiding = clips_with(&|t| matches!(t, gltf_ext::PointerTarget::Node(_, gltf_ext::NodeValue::Visible)));
    if hiding > 0 {
        out.push(format!("what {} show and hide", some(hiding, "clip", "clips")));
    }
    let scenes = gltf.scenes().count().saturating_sub(1);
    if scenes > 0 {
        out.push(some(scenes, "other scene", "other scenes"));
    }
    out
}

/// The animations of a file's nodes and the skeletons of its skinned ones:
/// `nodes` as [`load_nodes`] read them, `indices` theirs in the file.
fn node_motion(
    (gltf, buffers, scene): (&gltf::Document, &[Vec<u8>], &gltf::Scene),
    pointers: &Pointers<'_>,
    nodes: &[LoadedNode],
    indices: &[usize],
    (name, warnings): (&str, &mut Vec<String>),
    settings: &ModelSettings,
) -> Result<FileMotion, String> {
    let n = nodes.len();
    let parents: Vec<Option<usize>> = nodes.iter().map(|n| n.parent).collect();
    let mut skins: Vec<Option<NodeSkin>> = (0..n).map(|_| None).collect();
    let mut bones = vec![false; n];
    let of_file: Vec<gltf::Node> = gltf.nodes().collect();
    let skin_of = |i: usize| of_file[indices[i]].skin().filter(|_| nodes[i].mesh.is_some());
    if gltf.animations().len() == 0 && pointers.channels.is_empty() && (0..n).all(|i| skin_of(i).is_none()) {
        return Ok(FileMotion::new(&parents, Vec::new(), skins, bones, Vec::new()));
    }
    // Its joints are the nodes, in the same order.
    let rig = Rig::new(gltf, pointers.json, scene, name)?;
    let (clips, _) = read_clips(gltf, buffers, &rig, None, pointers, (name, warnings), settings)?;
    for (i, bound) in skins.iter_mut().enumerate() {
        let Some(skin) = skin_of(i) else { continue };
        let mut joints = Vec::new();
        for joint in skin.joints() {
            match rig.of_node[joint.index()] {
                u16::MAX => return Err(format!("{name}: a skin's joint isn't in the scene")),
                j => joints.push(usize::from(j)),
            }
        }
        for &j in &joints {
            bones[j] = true;
        }
        let reader = skin.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
        let mut inverse: Vec<Mat4> = reader
            .read_inverse_bind_matrices()
            .map(|m| m.map(|m| Mat4::from_cols_array_2d(&m)).collect())
            .unwrap_or_default();
        inverse.resize(joints.len(), Mat4::IDENTITY);
        *bound = Some(NodeSkin::of(i, &joints, inverse, &rig.joints, &clips));
    }
    let shapes = nodes.iter().enumerate().map(|(i, node)| {
        let mesh = node.mesh.as_ref()?;
        NodeShapes::of(i, &mesh.data.morph_targets, &mesh.morph_defaults, &clips)
    });
    let shapes = shapes.collect();
    Ok(FileMotion::new(&parents, clips, skins, bones, shapes))
}

/// One mesh of meshes grouped by material, with each group's index range
/// and material.
fn merge_by_material(by_material: Vec<(usize, MeshData)>) -> (MeshData, Vec<(Range<u32>, usize)>) {
    let mut data = MeshData::default();
    let mut parts = Vec::with_capacity(by_material.len());
    for (material, part) in by_material {
        let base = data.positions.len() as u32;
        let first = data.indices.len() as u32;
        data.positions.extend(part.positions);
        data.normals.extend(part.normals);
        data.uvs.extend(part.uvs);
        data.colors.extend(part.colors);
        data.uvs1.extend(part.uvs1);
        data.joints.extend(part.joints);
        data.weights.extend(part.weights);
        merge_targets(
            &mut data.morph_targets,
            base as usize,
            part.morph_targets,
            data.positions.len(),
        );
        data.indices.extend(part.indices.iter().map(|i| i + base));
        parts.push((first..data.indices.len() as u32, material));
    }
    (data, parts)
}

/// A glTF file's materials, how their textures lie on meshes, and their
/// decoded images (see [`Loaded`]).
struct FileMaterials {
    materials: Vec<LoadedMaterial>,
    /// How each material's textures lie on its meshes (`KHR_texture_transform`).
    mappings: Vec<UvMapping>,
    images: Vec<Image>,
    blocks: Vec<Option<Blocks>>,
    image_sources: Vec<Option<String>>,
}

/// Reads every material of `gltf`, decoding each image it uses once (or
/// keeping it in its block format, when `gpu` samples that).
#[allow(clippy::too_many_arguments)]
fn read_materials(
    gltf: &gltf::Document,
    buffers: &[Vec<u8>],
    json: &serde_json::Value,
    preferred_image: &[Option<usize>],
    name: &str,
    settings: &ModelSettings,
    (have, gpu): (&dyn Fn(&str) -> bool, GpuFormats),
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
    warnings: &mut Vec<String>,
) -> Result<FileMaterials, String> {
    let folder = folder_of(name);
    let sway = settings.sway.unwrap_or(0.0);
    // What moves in the wind is a plant, and its leaves are thin.
    let light_through = settings.light_through.unwrap_or(if sway > 0.0 { 0.5 } else { 0.0 });

    // Materials, with each image decoded once.
    let mut images = Images {
        decoded: Vec::new(),
        blocks: Vec::new(),
        gpu,
        keys: Vec::new(),
        sources: Vec::new(),
        have,
        document: gltf,
        buffers,
        folder,
        name,
    };
    let mut materials: Vec<LoadedMaterial> = Vec::new();
    // How each material's textures lie on its meshes (`KHR_texture_transform`).
    let mut mappings: Vec<UvMapping> = Vec::new();
    for material in gltf.materials() {
        let pbr = material.pbr_metallic_roughness();
        let [r, g, b, a] = pbr.base_color_factor();
        let extensions = material
            .index()
            .map(|i| gltf_ext::material_extensions(json, i, name, warnings));
        let strength = extensions.as_ref().map_or(1.0, |e| e.emissive_strength);
        let [er, eg, eb] = material.emissive_factor().map(|c| c * strength);
        let unlit = extensions.as_ref().is_some_and(|e| e.unlit);
        let mut layers = extensions.as_ref().map_or(super::MaterialLayers::NONE, |e| e.layers);
        let layer_textures = extensions
            .as_ref()
            .map_or([None; super::MAP_KINDS], |e| e.layer_textures);

        let mut get = |t: Option<gltf::Texture>| match t {
            Some(t) => images.texture(&t, preferred_image, warnings, read).map(Some),
            None => Ok(None),
        };
        let image = get(pbr.base_color_texture().map(|i| i.texture()))?;
        let emissive_map = get(material.emissive_texture().map(|i| i.texture()))?;
        let normal = material.normal_texture();
        let normal_strength = normal.as_ref().map_or(1.0, |n| n.scale());
        let normal_map = get(normal.map(|n| n.texture()))?;
        // glTF keeps roughness in green and metalness in blue, and
        // occlusion in red of its own image, often the same one.
        let mr = pbr.metallic_roughness_texture().map(|i| i.texture().source().index());
        let occlusion = material.occlusion_texture().map(|i| i.texture().source().index());
        let orm_map = match (mr, occlusion) {
            (None, None) => None,
            (Some(m), Some(o)) if m == o => Some(images.get(m, read)?),
            (m, o) => Some(images.orm(m, o, read)?),
        };
        // glTF alpha is coverage, independent of optical transmission.
        let blend = match material.alpha_mode() {
            gltf::material::AlphaMode::Opaque => Blend::Opaque,
            gltf::material::AlphaMode::Mask => Blend::Cutout,
            gltf::material::AlphaMode::Blend => Blend::Transparent,
        };
        // A custom shader and its values, from the extras.
        let extras = material
            .index()
            .map_or(&serde_json::Value::Null, |i| &json["materials"][i]["extras"]);
        let (custom, shader) = match super::material_extras::CustomExtras::read(extras) {
            Ok(Some(c)) => (
                Some(c.params),
                c.shader.map(|s| crate::tilemap::resolve_relative_asset(name, &s)),
            ),
            Ok(None) => (None, None),
            Err(e) => {
                warnings.push(format!(
                    "{name}: material \"{}\": {e}; it is drawn without its custom values",
                    material.name().unwrap_or("")
                ));
                (None, None)
            }
        };
        let label = material.name().unwrap_or("");
        let mut mapping = UvMapping::PLAIN;
        let mut texture_transform_overrides = super::TextureTransformOverrides::default();
        let mut orm_maps = OrmMaps::Both;
        if let Some(e) = extensions {
            mapping = e.mapping;
            orm_maps = e.orm_maps;
            if shader.is_none() {
                mapping.set = e.primary_set;
                texture_transform_overrides = e.overrides;
            } else if e.overrides != texture_transform_overrides {
                warnings.push(format!(
                    "{name}: material {label:?} uses a custom shader; every map follows its first texture's mapping"
                ));
            }
        }
        mappings.push(mapping);
        if layers.is_on() && shader.is_some() {
            warnings.push(format!(
                "{name}: material \"{label}\": its layers (clear coat, sheen, ...) are drawn by the \
                 built-in shader, not its custom one; they are left out"
            ));
            layers = super::MaterialLayers::NONE;
        }
        let layer_maps = if layers.is_on() {
            layer_maps(
                &layer_textures,
                gltf,
                &mut images,
                preferred_image,
                read,
                warnings,
                (name, label),
            )?
        } else {
            [None; super::MAP_KINDS]
        };
        let weathers = blend != Blend::Transparent && !unlit && shader.is_none() && gltf.skins().len() == 0;
        let weathering = f32::from(u8::from(weathers));
        let leaf = blend == Blend::Cutout || material.double_sided();
        materials.push(LoadedMaterial {
            name: material.name().unwrap_or("").to_string(),
            color: Color::rgba(to_srgb(r), to_srgb(g), to_srgb(b), a),
            roughness: pbr.roughness_factor(),
            metallic: pbr.metallic_factor(),
            emissive: Color::rgb(to_srgb(er), to_srgb(eg), to_srgb(eb)),
            image,
            normal_map,
            normal_strength,
            orm_map,
            emissive_map,
            blend,
            double_sided: material.double_sided(),
            custom,
            shader,
            unlit,
            layers,
            layer_maps,
            texture_transform: mapping.transform,
            texture_transform_overrides,
            orm_maps,
            alpha_cutoff: material.alpha_cutoff().unwrap_or(0.5),
            weathering,
            sway,
            light_through: if leaf { light_through } else { 0.0 },
        });
    }
    Ok(FileMaterials {
        materials,
        mappings,
        image_sources: images.sources,
        images: images.decoded,
        blocks: images.blocks,
    })
}

/// A material's layer maps (`textures`, the file's texture indices) read
/// as images: at most two distinct images, as the renderer binds (more are
/// left out, with a warning). `(file, label)` name the material.
fn layer_maps(
    textures: &[Option<usize>; super::MAP_KINDS],
    gltf: &gltf::Document,
    images: &mut Images,
    preferred_image: &[Option<usize>],
    read: Read,
    warnings: &mut Vec<String>,
    (file, label): (&str, &str),
) -> Result<[Option<usize>; super::MAP_KINDS], String> {
    use super::{LayerSlots, MapKind as K};
    const KINDS: [K; super::MAP_KINDS] = [
        K::Clearcoat,
        K::ClearcoatRoughness,
        K::ClearcoatNormal,
        K::SheenColor,
        K::SheenRoughness,
        K::Specular,
        K::SpecularColor,
        K::Anisotropy,
        K::Iridescence,
        K::IridescenceThickness,
        K::Transmission,
        K::Thickness,
        K::DiffuseTransmissionColor,
        K::DiffuseTransmission,
        K::ScatterColor,
        K::Scatter,
    ];
    let mut out = [None; super::MAP_KINDS];
    for (slot, texture) in out.iter_mut().zip(textures) {
        let Some(texture) = texture.and_then(|t| gltf.textures().nth(t)) else {
            continue;
        };
        *slot = Some(images.texture(&texture, preferred_image, warnings, read)?);
    }
    let (slots, needed) = LayerSlots::place(std::array::from_fn(|k| (out[k].map(|i| i as u32), KINDS[k])));
    if needed > 2 {
        warnings.push(format!(
            "{file}: material \"{label}\" reads {needed} images for its layers; the renderer binds two, \
             so the maps in the others are left out"
        ));
        for (k, map) in out.iter_mut().enumerate() {
            if (slots.packed >> (2 * k)) & 3 == 0 {
                *map = None;
            }
        }
    }
    Ok(out)
}

/// The names of `mesh`'s morph targets: from its extras' `targetNames`
/// (the usual way exporters name them), else `<mesh>.<i>`.
fn target_names(mesh: &gltf::Mesh) -> Vec<String> {
    let count = mesh.primitives().map(|p| p.morph_targets().len()).max().unwrap_or(0);
    let named: Vec<String> = mesh
        .extras()
        .as_ref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw.get()).ok())
        .and_then(|v| {
            let names = v.get("targetNames")?.as_array()?;
            names.iter().map(|n| n.as_str().map(str::to_string)).collect()
        })
        .unwrap_or_default();
    let mesh_name = mesh
        .name()
        .map_or_else(|| format!("mesh {}", mesh.index()), str::to_string);
    (0..count)
        .map(|i| named.get(i).cloned().unwrap_or_else(|| format!("{mesh_name}.{i}")))
        .collect()
}

/// Adds the morph targets of corners `before..` of a mesh (`new`, one
/// position offset per such corner, normal offsets optional) to its
/// targets `into` (each with `before` offsets), matched by name; then pads
/// every target with zero offsets to `corners`, so corners without a
/// target don't move.
fn merge_targets(into: &mut Vec<MorphTarget>, before: usize, new: Vec<MorphTarget>, corners: usize) {
    for target in new {
        let at = match into.iter().position(|t| t.name == target.name) {
            Some(at) => at,
            None => {
                into.push(
                    MorphTarget::new(target.name.clone(), vec![Vec3::ZERO; before])
                        .with_normals(vec![Vec3::ZERO; before]),
                );
                into.len() - 1
            }
        };
        let t = &mut into[at];
        t.positions.extend(target.positions);
        if target.normals.is_empty() {
            t.normals.resize(t.positions.len(), Vec3::ZERO);
        } else {
            t.normals.extend(target.normals);
        }
    }
    for t in into {
        t.positions.resize(corners, Vec3::ZERO);
        t.normals.resize(corners, Vec3::ZERO);
    }
}

/// The file's `KHR_animation_pointer` channels, with its JSON to read them.
struct Pointers<'a> {
    json: &'a serde_json::Value,
    channels: &'a [gltf_ext::PointerChannel],
}

/// The material values a clip animates: material index, value, keys.
type ClipMaterials = Vec<(usize, super::MaterialProperty, super::AnimationTrack)>;

/// The file's animations as clips on the rig's skeleton, and the
/// material values each animates (`KHR_animation_pointer`), to resolve
/// once the materials are made. A pointer channel the engine doesn't play
/// is left out with a warning (into `warnings`, naming file `name`). The
/// shape keys are those of `data`, the whole file as one mesh; without it
/// each node keeps its own ([`shape_track`]).
fn read_clips(
    document: &gltf::Document,
    buffers: &[Vec<u8>],
    rig: &Rig,
    data: Option<&MeshData>,
    pointers: &Pointers<'_>,
    (name, warnings): (&str, &mut Vec<String>),
    settings: &ModelSettings,
) -> Result<(Vec<super::AnimationClip>, Vec<ClipMaterials>), String> {
    use super::{AnimatedProperty, AnimationClip, Interpolation, JointAnimation, PropertyAnimation, Skeleton};
    use gltf::animation::util::ReadOutputs;
    let source = Skeleton::try_new(rig.joints.clone())?;
    let mut materials_of = Vec::new();
    let mut clips = document
        .animations()
        .map(|animation| {
            // For warnings.
            let label = animation.name().map_or_else(String::new, |n| format!(" \"{n}\""));
            let here = format!("{name}: animation {}{label}", animation.index());
            let mut tracks: Vec<JointAnimation> = Vec::new();
            let mut morphs = Vec::new();
            let mut properties: Vec<PropertyAnimation> = Vec::new();
            let mut materials: ClipMaterials = Vec::new();
            for channel in pointers.channels.iter().filter(|c| c.animation == animation.index()) {
                let target = match gltf_ext::pointer_target(pointers.json, &channel.pointer) {
                    Ok(target) => target,
                    Err(why) => {
                        warnings.push(format!(
                            "{name}: animation {}: doesn't play its KHR_animation_pointer channel {}: {why}",
                            animation.index(),
                            channel.pointer
                        ));
                        continue;
                    }
                };
                let components = target.components();
                let read = |index| gltf_ext::accessor_values(pointers.json, buffers, index, components);
                let (Some(times), Some(values)) = (
                    gltf_ext::accessor_values(pointers.json, buffers, channel.input, 1),
                    read(channel.output),
                ) else {
                    warnings.push(format!(
                        "{name}: animation {}: doesn't play its KHR_animation_pointer channel {}: \
                         its keys aren't {components}-component numbers this loader reads",
                        animation.index(),
                        channel.pointer
                    ));
                    continue;
                };
                let values: Vec<glam::Vec4> = values
                    .chunks_exact(components)
                    .map(|v| {
                        let mut out = glam::Vec4::ZERO;
                        for (i, c) in v.iter().enumerate() {
                            out[i] = *c;
                        }
                        out
                    })
                    .collect();
                match target {
                    gltf_ext::PointerTarget::Node(node, value) => {
                        let at_node = (here.as_str(), "node", node);
                        let joint = rig.of_node.get(node).copied().unwrap_or(u16::MAX);
                        if joint == u16::MAX {
                            continue; // not in the scene
                        }
                        let joint = usize::from(joint);
                        if value == gltf_ext::NodeValue::Visible {
                            // A boolean: anything but 0 shows.
                            let values = values
                                .into_iter()
                                .map(|v| if v.x != 0.0 { glam::Vec4::X } else { glam::Vec4::ZERO })
                                .collect();
                            let Some(track) = usable_track(times, values, channel.interpolation, at_node, warnings)
                            else {
                                continue;
                            };
                            properties.retain(|p| p.target != AnimatedProperty::JointVisible(joint));
                            properties.push(PropertyAnimation::new(AnimatedProperty::JointVisible(joint), track));
                            continue;
                        }
                        let Some(track) = usable_track(times, values, channel.interpolation, at_node, warnings) else {
                            continue;
                        };
                        let at = tracks.iter().position(|t| t.joint == joint).unwrap_or_else(|| {
                            tracks.push(JointAnimation::new(joint, rig.joints[joint].name.clone()));
                            tracks.len() - 1
                        });
                        match value {
                            gltf_ext::NodeValue::Translation => tracks[at].translation = Some(track),
                            gltf_ext::NodeValue::Rotation => tracks[at].rotation = Some(track),
                            _ => tracks[at].scale = Some(track),
                        }
                    }
                    gltf_ext::PointerTarget::Material(material, property) => {
                        let at = (here.as_str(), "material", material);
                        let Some(track) = usable_track(times, values, channel.interpolation, at, warnings) else {
                            continue;
                        };
                        materials.retain(|(m, p, _)| (*m, *p) != (material, property));
                        materials.push((material, property, track));
                    }
                }
            }
            let extras = animation
                .extras()
                .as_ref()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw.get()).ok());
            let animated = extras
                .as_ref()
                .and_then(|e| e.get("ponkoAnimatedTargets"))
                .and_then(|v| v.as_array());
            for channel in animation.channels() {
                // gltf-json leaves channel targets unchecked, and the gltf
                // crate unwraps them: check the node, and skip paths of
                // extensions this loader doesn't read (such as "pointer").
                let target = &document.as_json().animations[animation.index()].channels[channel.index()].target;
                if target.node.value() >= document.nodes().len() {
                    return Err(format!(
                        "animation {}: a channel targets node {}, which doesn't exist",
                        animation.index(),
                        target.node.value()
                    ));
                }
                if !matches!(target.path, gltf::json::validation::Checked::Valid(_)) {
                    continue;
                }
                let joint = rig.of_node[channel.target().node().index()];
                if joint == u16::MAX {
                    continue;
                }
                let joint = usize::from(joint);
                let at_node = (here.as_str(), "node", target.node.value());
                let reader = channel.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
                let times: Vec<f32> = reader.read_inputs().ok_or("animation has no key times")?.collect();
                let interpolation = match channel.sampler().interpolation() {
                    gltf::animation::Interpolation::Step => Interpolation::Step,
                    gltf::animation::Interpolation::Linear => Interpolation::Linear,
                    gltf::animation::Interpolation::CubicSpline => Interpolation::CubicSpline,
                };
                let (property, values) = match reader.read_outputs().ok_or("animation has no values")? {
                    ReadOutputs::Translations(v) => (0, v.map(|v| Vec3::from(v).extend(0.0)).collect()),
                    ReadOutputs::Rotations(v) => (1, v.into_f32().map(glam::Vec4::from).collect()),
                    ReadOutputs::Scales(v) => (2, v.map(|v| Vec3::from(v).extend(0.0)).collect()),
                    ReadOutputs::MorphTargetWeights(v) => {
                        let mesh = channel.target().node().mesh().ok_or("weight channel has no mesh")?;
                        let names = target_names(&mesh);
                        let values: Vec<f32> = v.into_f32().collect();
                        let multiple = if interpolation == Interpolation::CubicSpline {
                            3
                        } else {
                            1
                        };
                        if names.is_empty() || values.len() != times.len() * multiple * names.len() {
                            return Err("invalid morph animation value count".into());
                        }
                        for (k, name) in names.iter().enumerate() {
                            if animated.is_some_and(|a| !a.iter().any(|v| v.as_str() == Some(name))) {
                                continue;
                            }
                            let name = match data {
                                Some(data) if !data.morph_targets.iter().any(|t| t.name == *name) => continue,
                                Some(_) => name.clone(),
                                None => shape_track(joint, name),
                            };
                            let values = values.iter().skip(k).step_by(names.len());
                            let values = values.map(|v| glam::Vec4::new(*v, 0., 0., 0.)).collect();
                            let Some(track) = usable_track(times.clone(), values, interpolation, at_node, warnings)
                            else {
                                continue;
                            };
                            if let Some(at) = morphs
                                .iter()
                                .position(|t: &super::MorphAnimation| *t.name == *name.as_str())
                            {
                                morphs.remove(at);
                            }
                            morphs.push(super::MorphAnimation::new(name, track));
                        }
                        continue;
                    }
                };
                let Some(track) = usable_track(times, values, interpolation, at_node, warnings) else {
                    continue;
                };
                let at = tracks.iter().position(|t| t.joint == joint).unwrap_or_else(|| {
                    tracks.push(JointAnimation::new(joint, rig.joints[joint].name.clone()));
                    tracks.len() - 1
                });
                match property {
                    0 => tracks[at].translation = Some(track),
                    1 => tracks[at].rotation = Some(track),
                    _ => tracks[at].scale = Some(track),
                }
            }
            materials_of.push(materials);
            Ok(AnimationClip::try_new(
                animation
                    .name()
                    .map_or_else(|| format!("animation {}", animation.index()), str::to_string),
                &source,
                tracks,
            )?
            .try_with_morph_tracks(morphs)?
            .try_with_property_tracks(properties)?)
        })
        .collect::<Result<Vec<_>, String>>()?;
    super::gltf_import::cut_clips(name, &source, &mut clips, &mut materials_of, settings, warnings)?;
    Ok((clips, materials_of))
}

/// A channel's track. Exporters write key times glTF doesn't allow: of keys
/// at the same time the last stays, and a channel that can't be played
/// (times that go back or are negative, values that don't fit) is `None`.
/// Both warn, saying where: `at` is the file and animation, what the channel
/// moves and its index.
fn usable_track(
    mut times: Vec<f32>,
    mut values: Vec<glam::Vec4>,
    interpolation: super::Interpolation,
    at: (&str, &str, usize),
    warnings: &mut Vec<String>,
) -> Option<super::AnimationTrack> {
    let per_key = if interpolation == super::Interpolation::CubicSpline {
        3
    } else {
        1
    };
    let keys = times.len();
    if values.len() == keys * per_key {
        let stays = |i: usize| times.get(i + 1) != Some(&times[i]);
        let mut value = 0..values.len();
        values.retain(|_| stays(value.next().unwrap_or(0) / per_key));
        times.dedup();
    }
    let dropped = keys - times.len();
    let track = super::AnimationTrack::try_new(times, values, interpolation);
    let problem = match &track {
        Ok(_) if dropped == 0 => return track.ok(),
        Ok(_) => format!("left out {dropped} of {keys} keys, at the time of the next one"),
        Err(e) => format!("doesn't play this channel: {}", e.message()),
    };
    let warning = format!("{}, {} {}: {problem}", at.0, at.1, at.2);
    // The morph targets of one channel share its times: said once.
    if warnings.last() != Some(&warning) {
        warnings.push(warning);
    }
    track.ok()
}

/// A morph target's offsets: none, or one per corner.
fn offsets(v: Vec<[f32; 3]>, corners: usize, name: &str) -> Result<Vec<Vec3>, String> {
    let v: Vec<Vec3> = v.into_iter().map(Vec3::from).collect();
    if !v.is_empty() && v.len() != corners {
        return Err(format!(
            "{name}: a morph target has {} offsets for {corners} corners",
            v.len()
        ));
    }
    Ok(v)
}

/// How one mesh of the file goes into the loaded mesh.
struct Part<'a> {
    /// Its node's matrix (only what its settings say when skinned).
    matrix: Mat4,
    binding: &'a Binding,
    /// Its morph targets' names.
    targets: &'a [String],
    /// Which texture coordinates its material's textures use, and how
    /// they're moved.
    mapping: UvMapping,
}

/// Puts a node's children on the stack so that they are visited in the order
/// of the file.
fn push_children(
    stack: &mut Vec<(usize, Mat4, gltf_levels::Tag)>,
    node: &gltf::Node,
    space: Mat4,
    tag: gltf_levels::Tag,
) {
    let at = stack.len();
    stack.extend(node.children().map(|c| (c.index(), space, tag)));
    stack[at..].reverse();
}

/// Adds one primitive's triangles to `out`, moved by its part's matrix.
/// Whether primitives of `mode` are drawn: triangles, as a list, a strip
/// or a fan (lines and points aren't).
fn drawn(mode: gltf::mesh::Mode) -> bool {
    use gltf::mesh::Mode;
    matches!(mode, Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan)
}

/// A primitive's `indices` as a triangle list, by glTF's rules for its
/// `mode`: a strip's triangle `i` is `i, i+1, i+2` with the first two
/// swapped on odd `i` (so every triangle keeps the strip's winding), a
/// fan's is `i+1, i+2, 0`. A list stays as it is.
fn triangle_list(mode: gltf::mesh::Mode, indices: Vec<u32>) -> Vec<u32> {
    use gltf::mesh::Mode;
    let triangles = indices.len().saturating_sub(2);
    match mode {
        Mode::TriangleStrip => (0..triangles)
            .flat_map(|i| {
                let (a, b, c) = (indices[i], indices[i + 1], indices[i + 2]);
                if i % 2 == 0 { [a, b, c] } else { [b, a, c] }
            })
            .collect(),
        Mode::TriangleFan => (0..triangles)
            .flat_map(|i| [indices[i + 1], indices[i + 2], indices[0]])
            .collect(),
        _ => indices,
    }
}

fn append(
    out: &mut MeshData,
    primitive: &gltf::Primitive,
    buffers: &[Vec<u8>],
    part_of: &Part,
    name: &str,
) -> Result<(), String> {
    let (matrix, binding) = (part_of.matrix, part_of.binding);
    let reader = primitive.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
    // Positions, normals and texture coordinates may be quantized
    // (`KHR_mesh_quantization`): read whatever their component type.
    let floats3 = |semantic: &gltf::Semantic| -> Result<Option<Vec<Vec3>>, String> {
        primitive
            .get(semantic)
            .map(|a| gltf_ext::read_floats::<3>(&a, buffers, name).map(|v| v.into_iter().map(Vec3::from).collect()))
            .transpose()
    };
    let uvs = |set: u32| -> Result<Vec<Vec2>, String> {
        Ok(primitive
            .get(&gltf::Semantic::TexCoords(set))
            .map(|a| gltf_ext::read_floats::<2>(&a, buffers, name))
            .transpose()?
            .map(|v| v.into_iter().map(Vec2::from).collect())
            .unwrap_or_default())
    };
    let positions: Vec<Vec3> =
        floats3(&gltf::Semantic::Positions)?.ok_or_else(|| format!("{name}: a mesh has no positions"))?;
    let mapping = part_of.mapping;
    let count = positions.len() as u32;
    let indices: Vec<u32> = match reader.read_indices() {
        Some(i) => i.into_u32().collect(),
        None => (0..count).collect(),
    };
    let indices = triangle_list(primitive.mode(), indices);
    let part = MeshData {
        positions,
        // Quantized normals needn't be unit length.
        normals: floats3(&gltf::Semantic::Normals)?
            .map(|n| n.into_iter().map(|n| n.normalize_or(Vec3::Y)).collect())
            .unwrap_or_default(),
        uvs: uvs(mapping.set)?,
        indices,
        // glTF's colors are linear; Color is sRGB.
        colors: reader
            .read_colors(0)
            .map(|c| {
                c.into_rgba_f32()
                    .map(|[r, g, b, a]| Color::rgba(to_srgb(r), to_srgb(g), to_srgb(b), a))
                    .collect()
            })
            .unwrap_or_default(),
        uvs1: uvs(1)?,
        ..Default::default()
    };
    match binding {
        Binding::None => {}
        Binding::Rigid(slot) => {
            out.joints.extend(std::iter::repeat_n([*slot, 0, 0, 0], count as usize));
            out.weights
                .extend(std::iter::repeat_n([1.0, 0.0, 0.0, 0.0], count as usize));
        }
        Binding::Skin(slots) => {
            let joints: Vec<[u16; 4]> = reader
                .read_joints(0)
                .map(|j| j.into_u16().collect())
                .unwrap_or_default();
            let weights: Vec<[f32; 4]> = reader
                .read_weights(0)
                .map(|w| w.into_f32().collect())
                .unwrap_or_default();
            if joints.len() != count as usize || weights.len() != count as usize {
                return Err(format!(
                    "{name}: a skinned mesh needs JOINTS_0 and WEIGHTS_0 on every corner"
                ));
            }
            let slot = |j: u16| {
                slots
                    .get(usize::from(j))
                    .copied()
                    .ok_or_else(|| format!("{name}: a corner names joint {j}, past its skin's joints"))
            };
            let (joints, weights) = strongest_influences(&reader, joints, weights);
            for (j, w) in joints.iter().zip(&weights) {
                let mut mapped = [0u16; 4];
                for k in 0..4 {
                    // Unused influences may name any joint.
                    mapped[k] = if w[k] > 0.0 { slot(j[k])? } else { 0 };
                }
                out.joints.push(mapped);
                out.weights.push(super::skin::normalized(*w));
            }
        }
    }
    part.problem().map_err(|e| format!("{name}: {e}"))?;
    let normals = part.normals_or_computed().into_owned();
    // A mirroring node flips triangles inside out: swap two corners back.
    let flips = matrix.determinant() < 0.0;
    let normal_matrix = Mat3::from_mat4(matrix).inverse().transpose();
    let base = out.positions.len() as u32;
    out.positions
        .extend(part.positions.iter().map(|p| matrix.transform_point3(*p)));
    out.normals
        .extend(normals.iter().map(|n| (normal_matrix * *n).normalize_or(Vec3::Y)));
    // Morph targets: offsets turn with the node (normals' by the normal
    // matrix, unnormalized: they're differences).
    let mut targets = Vec::new();
    for (k, target) in primitive.morph_targets().enumerate() {
        let corners = count as usize;
        let read = |a: Option<gltf::Accessor>| -> Result<Vec<Vec3>, String> {
            let v = match a {
                Some(a) => gltf_ext::read_floats::<3>(&a, buffers, name)?,
                None => Vec::new(),
            };
            offsets(v, corners, name)
        };
        let (positions, normals) = (read(target.positions())?, read(target.normals())?);
        targets.push(
            MorphTarget::new(
                part_of.targets.get(k).cloned().unwrap_or_else(|| format!("{name}.{k}")),
                if positions.is_empty() {
                    vec![Vec3::ZERO; corners]
                } else {
                    positions.iter().map(|d| matrix.transform_vector3(*d)).collect()
                },
            )
            .with_normals(normals.iter().map(|d| normal_matrix * *d).collect()),
        );
    }
    merge_targets(&mut out.morph_targets, base as usize, targets, out.positions.len());
    if part.uvs.is_empty() {
        out.uvs.extend(std::iter::repeat_n(Vec2::ZERO, count as usize));
    } else {
        out.uvs.extend(part.uvs);
    }
    if part.uvs1.is_empty() {
        out.uvs1.extend(std::iter::repeat_n(Vec2::ZERO, count as usize));
    } else {
        out.uvs1.extend(part.uvs1);
    }
    if part.colors.is_empty() {
        out.colors.extend(std::iter::repeat_n(Color::WHITE, count as usize));
    } else {
        out.colors.extend(part.colors);
    }
    for tri in part.indices.as_chunks::<3>().0 {
        let [a, b, c] = [tri[0] + base, tri[1] + base, tri[2] + base];
        out.indices.extend(if flips { [a, c, b] } else { [a, b, c] });
    }
    Ok(())
}

/// Each corner's four strongest influences of all the primitive's sets
/// (`JOINTS_1`, `WEIGHTS_1` and on), given the first set. The engine skins
/// with four; a file may have more.
fn strongest_influences<'a, 's, F>(
    reader: &gltf::mesh::Reader<'a, 's, F>,
    mut joints: Vec<[u16; 4]>,
    mut weights: Vec<[f32; 4]>,
) -> (Vec<[u16; 4]>, Vec<[f32; 4]>)
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    let more = (1..).map_while(|set| {
        Some((
            reader.read_joints(set)?.into_u16(),
            reader.read_weights(set)?.into_f32(),
        ))
    });
    for (set_joints, set_weights) in more {
        let first = joints.iter_mut().zip(&mut weights);
        for ((j, w), (more_j, more_w)) in first.zip(set_joints.zip(set_weights)) {
            let usable = |w: f32| if w.is_finite() { w.max(0.0) } else { 0.0 };
            let mut all: [(f32, u16); 8] = std::array::from_fn(|k| match k.checked_sub(4) {
                None => (usable(w[k]), j[k]),
                Some(k) => (usable(more_w[k]), more_j[k]),
            });
            all.sort_by(|a, b| b.0.total_cmp(&a.0));
            *w = std::array::from_fn(|k| all[k].0);
            *j = std::array::from_fn(|k| all[k].1);
        }
    }
    (joints, weights)
}

/// The matrix that takes a primitive's positions back to the size they had
/// before `ponko cook` quantized them (see
/// [`gltf_ext::fold_quantized_positions`]).
fn dequantization(dequantize: &[Vec<Mat4>], mesh: &gltf::Mesh, primitive: &gltf::Primitive) -> Mat4 {
    dequantize
        .get(mesh.index())
        .and_then(|list| list.get(primitive.index()))
        .copied()
        .unwrap_or(Mat4::IDENTITY)
}

/// The file's images, decoded on first use.
struct Images<'a> {
    decoded: Vec<Image>,
    /// Images kept in their block format (`decoded` holds only their size).
    blocks: Vec<Option<Blocks>>,
    /// The block formats images may stay in.
    gpu: GpuFormats,
    /// What each of `decoded` is, so each is decoded or merged once.
    keys: Vec<Key>,
    /// Which files each of `decoded` came from (see `Loaded::image_sources`).
    sources: Vec<Option<String>>,
    have: &'a dyn Fn(&str) -> bool,
    document: &'a gltf::Document,
    buffers: &'a [Vec<u8>],
    folder: &'a str,
    name: &'a str,
}

#[derive(PartialEq)]
enum Key {
    /// An image of the file.
    Image(usize),
    /// An ORM image made from glTF's metallic-roughness and occlusion images.
    Orm(Option<usize>, Option<usize>),
}

type Read<'r> = &'r mut dyn FnMut(&str) -> Result<Vec<u8>, String>;

/// What [`Images::cooked_orm`] found: the cooked ORM image, or the file it
/// read to find out (its name and bytes), if it read one.
#[cfg(feature = "compressed-textures")]
type Orm = Result<(Image, Option<Blocks>), Option<(String, Vec<u8>)>>;

impl Images<'_> {
    /// Texture `texture`'s image, decoded: its index in `decoded`. An image
    /// it has through an extension the build reads (KTX2, WebP) comes
    /// first, its core image if that fails.
    fn texture(
        &mut self,
        texture: &gltf::Texture,
        preferred: &[Option<usize>],
        warnings: &mut Vec<String>,
        read: Read,
    ) -> Result<usize, String> {
        if let Some(Some(image)) = preferred.get(texture.index()) {
            match self.get(*image, read) {
                Ok(at) => return Ok(at),
                Err(e) => warnings.push(format!("{e}; its fallback image loads instead")),
            }
        }
        self.get(texture.source().index(), read)
    }

    /// Image `index`, decoded: its index in `decoded`.
    fn get(&mut self, index: usize, read: Read) -> Result<usize, String> {
        if let Some(at) = self.keys.iter().position(|k| *k == Key::Image(index)) {
            return Ok(at);
        }
        let source = self.source(index);
        let (image, blocks) = match &source {
            Some(s) if (self.have)(s) => ((0, 0, Vec::new()), None),
            _ => self.decode(index, self.gpu, read)?,
        };
        Ok(self.add(Key::Image(index), image, blocks, source))
    }

    /// The asset name of image `index`, if it's a file of its own.
    fn source(&self, index: usize) -> Option<String> {
        match self.document.images().nth(index)?.source() {
            gltf::image::Source::Uri { uri, .. } if !uri.starts_with("data:") => {
                Some(beside(self.folder, &percent_decode(uri)))
            }
            _ => None,
        }
    }

    /// An ORM image from glTF's metallic-roughness image (roughness in
    /// green, metalness in blue) and occlusion image (red), either of
    /// which can be missing: what's missing is 1.
    fn orm(&mut self, metal_rough: Option<usize>, occlusion: Option<usize>, read: Read) -> Result<usize, String> {
        let key = Key::Orm(metal_rough, occlusion);
        if let Some(at) = self.keys.iter().position(|k| *k == key) {
            return Ok(at);
        }
        let file = |i: Option<usize>| i.map_or(Some(String::new()), |i| self.source(i));
        let source = file(metal_rough)
            .zip(file(occlusion))
            .map(|(m, o)| format!("orm:{m}|{o}"));
        if let Some(s) = &source
            && (self.have)(s)
        {
            return Ok(self.add(key, (0, 0, Vec::new()), None, source));
        }
        // An image file `ponko cook` merged them into: as it is. Otherwise
        // the file it read is decoded below without reading it again.
        #[cfg(feature = "compressed-textures")]
        let mut spare = match self.cooked_orm(metal_rough, occlusion, read)? {
            Ok((image, blocks)) => return Ok(self.add(key, image, blocks, source)),
            Err(read_file) => read_file,
        };
        #[cfg(not(feature = "compressed-textures"))]
        let mut spare: Option<(String, Vec<u8>)> = None;
        let read: Read = &mut |file: &str| match spare.take_if(|(f, _)| f == file) {
            Some((_, bytes)) => Ok(bytes),
            None => read(file),
        };
        // Merged on the CPU: both as RGBA8.
        let rgba = GpuFormats::default();
        let occlusion = occlusion.map(|o| self.decode(o, rgba, read).map(|d| d.0)).transpose()?;
        let mut orm = match metal_rough {
            Some(m) => self.decode(m, rgba, read)?.0,
            None => {
                let (w, h, _) = occlusion.as_ref().expect("one of the two is there");
                (*w, *h, vec![255; (*w * *h * 4) as usize])
            }
        };
        let pixels = orm.2.as_chunks_mut::<4>().0;
        match occlusion {
            // Red from the occlusion image, when it lines up texel for texel.
            Some((w, h, ao)) if (w, h) == (orm.0, orm.1) => {
                for (px, o) in pixels.iter_mut().zip(ao.as_chunks::<4>().0) {
                    px[0] = o[0];
                }
            }
            _ => pixels.iter_mut().for_each(|px| px[0] = 255),
        }
        Ok(self.add(key, orm, None, source))
    }

    /// The ORM image of a metallic-roughness and an occlusion image, when
    /// `ponko cook` already merged them into the first's file (the second's
    /// without one): a KTX2 file whose [`ORM_KEY`](crate::compressed::ORM_KEY)
    /// names these two files. Kept in its block format, as any image; so a
    /// model that isn't cooked itself keeps its merged occlusion compressed.
    /// When it isn't one: the file it read (its name and bytes), if any.
    #[cfg(feature = "compressed-textures")]
    fn cooked_orm(&self, metal_rough: Option<usize>, occlusion: Option<usize>, read: Read) -> Result<Orm, String> {
        let Some(holder) = metal_rough.or(occlusion) else {
            return Ok(Err(None));
        };
        let name = |i: Option<usize>| match i {
            Some(i) => self.source(i),
            None => Some(String::new()),
        };
        let (Some(file), Some(m), Some(o)) = (self.source(holder), name(metal_rough), name(occlusion)) else {
            return Ok(Err(None));
        };
        let Ok(bytes) = read(&file) else {
            return Ok(Err(None));
        };
        let Some(note) = crate::compressed::orm_note(&bytes) else {
            return Ok(Err(Some((file, bytes))));
        };
        let resolve = |part: &str| {
            if part.is_empty() {
                String::new()
            } else {
                beside(&file, part)
            }
        };
        match note.split_once('|') {
            Some((a, b)) if resolve(a) == m && resolve(b) == o => {
                if let Some(decoded) = take_predecoded(holder, self.gpu) {
                    return Ok(Ok(decoded));
                }
                let what = format!("image {holder} of {}", self.name);
                decode_bytes(bytes, self.name, &what, self.gpu).map(Ok)
            }
            _ => Ok(Err(Some((file, bytes)))),
        }
    }

    fn add(&mut self, key: Key, image: Image, blocks: Option<Blocks>, source: Option<String>) -> usize {
        self.keys.push(key);
        self.sources.push(source);
        self.decoded.push(image);
        self.blocks.push(blocks);
        self.decoded.len() - 1
    }

    /// Decodes image `index` of the file to RGBA8, or keeps it in a block
    /// format of `gpu`.
    fn decode(&self, index: usize, gpu: GpuFormats, read: Read) -> Result<(Image, Option<Blocks>), String> {
        let image = self
            .document
            .images()
            .nth(index)
            .ok_or_else(|| format!("{}: image {index} isn't in the file", self.name))?;
        decode(&image, self.buffers, self.folder, read, self.name, gpu)
    }
}

/// Decodes an image of the file to RGBA8; a KTX2 image in a block format
/// `gpu` samples stays as it is (its size and blocks).
fn decode(
    image: &gltf::Image,
    buffers: &[Vec<u8>],
    folder: &str,
    read: Read,
    name: &str,
    gpu: GpuFormats,
) -> Result<(Image, Option<Blocks>), String> {
    if let Some(decoded) = take_predecoded(image.index(), gpu) {
        return Ok(decoded);
    }
    let bytes = match image.source() {
        gltf::image::Source::View { view, .. } => {
            let buffer = &buffers[view.buffer().index()];
            buffer
                .get(view.offset()..view.offset() + view.length())
                .ok_or_else(|| format!("{name}: an image is past the end of its buffer"))?
                .to_vec()
        }
        gltf::image::Source::Uri { uri, .. } => fetch(uri, folder, read)?,
    };
    decode_bytes(bytes, name, &format!("image {} of {name}", image.index()), gpu)
}

/// Image `index` of the file being parsed, if it was decoded before the
/// parse for `gpu` ([`Parse::with_images`]).
fn take_predecoded(index: usize, gpu: GpuFormats) -> Option<(Image, Option<Blocks>)> {
    DECODED.with(|d| {
        let mut d = d.borrow_mut();
        let fits = d
            .get(&index)
            .is_some_and(|(_, _, formats)| formats.is_none_or(|f| f == gpu));
        let (image, blocks, _) = if fits { d.remove(&index)? } else { return None };
        Some((image, blocks))
    })
}

/// [`decode`] of an image's bytes.
fn decode_bytes(bytes: Vec<u8>, name: &str, what: &str, gpu: GpuFormats) -> Result<(Image, Option<Blocks>), String> {
    // Any format the build reads: KTX2 (`KHR_texture_basisu`) and WebP
    // (`EXT_texture_webp`) too, with their features.
    let broken = |e: crate::error::Error| format!("{name}: an image can't be read: {e}");
    #[cfg(feature = "compressed-textures")]
    if let Some(decoded) = crate::compressed::decode(&bytes, name, what, gpu) {
        return Ok(match decoded.map_err(broken)? {
            crate::compressed::Decoded::Rgba(i) => ((i.width, i.height, i.rgba), None),
            crate::compressed::Decoded::Blocks(b) => ((b.width, b.height, Vec::new()), Some(b)),
        });
    }
    #[cfg(not(feature = "compressed-textures"))]
    let _ = gpu;
    let decoded = crate::assets::decode_image(&bytes, name, what).map_err(broken)?;
    Ok(((decoded.width, decoded.height, decoded.rgba), None))
}

/// The bytes a URI names: inline base64 data, or a file next to the glTF.
pub(super) fn fetch(
    uri: &str,
    folder: &str,
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    if let Some(data) = inline_data(uri) {
        return base64(data?);
    }
    read(&beside(folder, &percent_decode(uri)))
}

/// The folder part of asset name `name`, with its trailing separator: what
/// relative URIs in it are joined to. `\\` counts too, for a file loaded by an
/// absolute Windows path.
pub(super) fn folder_of(name: &str) -> &str {
    name.rfind(['/', '\\']).map_or("", |i| &name[..=i])
}

/// `%20` and friends in file names.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The most elements an accessor without data (all zeros) may have where
/// `read_floats` reads it: 16 Mi, far more than a mesh of zeros needs.
const MAX_ZERO_ELEMENTS: usize = 1 << 24;

/// Refuses a primitive whose `POSITION` names a missing accessor, before
/// gltf-json's validation, which looks that accessor up without checking
/// (a panic in every build). `gltf_ext::prepare` runs it on the JSON
/// before `Document::from_json`.
pub(super) fn check_position_indices(json: &gltf::json::Root) -> Result<(), String> {
    use gltf::json::validation::Checked;
    for (m, mesh) in json.meshes.iter().enumerate() {
        for primitive in &mesh.primitives {
            if let Some(index) = primitive.attributes.get(&Checked::Valid(gltf::Semantic::Positions))
                && index.value() >= json.accessors.len()
            {
                return Err(format!(
                    "mesh {m}: POSITION names accessor {}, which doesn't exist",
                    index.value()
                ));
            }
        }
    }
    Ok(())
}

/// Checks every accessor this loader reads before anything reads it:
///
/// - What the gltf crate's readers read (colors, joints, weights, indices,
///   tangents, inverse binds, key times and values) has a type glTF allows
///   for its use, at least one element, a stride of at least one element
///   and an end a `usize` holds. The readers assume all of these: another
///   type reaches an `unreachable!` (a panic in every build) or a debug
///   assertion, and the others overflow their size arithmetic. (Such an
///   accessor past the end of its view is fine: they find no data there.)
/// - What `gltf_ext::read_floats` reads (positions, normals, texture
///   coordinates, morph offsets, of any component type for
///   `KHR_mesh_quantization`) fits its view, since it sets aside room for
///   every element first; one without a view (zeros) has at most
///   [`MAX_ZERO_ELEMENTS`].
/// - A primitive's attributes and morph offsets all have `POSITION`'s
///   count, as glTF requires.
fn check_accessors(document: &gltf::Document) -> Result<(), String> {
    use gltf::Semantic;
    use gltf::accessor::{DataType::*, Dimensions, Dimensions::*};
    use gltf::json::validation::Checked;

    /// Integer types a normalized rotation or weight may use, and floats.
    const NORMALIZED: &[gltf::accessor::DataType] = &[I8, U8, I16, U16, F32];
    /// Any component type: `read_floats` reads them all.
    const ANY: &[gltf::accessor::DataType] = &[I8, U8, I16, U16, U32, F32];
    // Where the last element ends, as the readers compute it, if a `usize`
    // holds it.
    let end = |view: &gltf::buffer::View, offset: usize, count: usize, size: usize| {
        let stride = view.stride().unwrap_or(size);
        if stride < size || count == 0 {
            return None;
        }
        stride.checked_mul(count - 1)?.checked_add(offset)?.checked_add(size)
    };
    // `whole`: the accessor must fit its view (`read_floats`).
    let check =
        |a: &gltf::Accessor, used_as: &str, dims: &[Dimensions], types: &[gltf::accessor::DataType], whole: bool| {
            let bad = |why: String| format!("accessor {} ({used_as}) {why}", a.index());
            if !dims.contains(&a.dimensions()) || !types.contains(&a.data_type()) {
                return Err(bad(format!(
                    "is {:?} {:?}, which glTF doesn't allow there",
                    a.dimensions(),
                    a.data_type()
                )));
            }
            match a.view() {
                Some(view) => match end(&view, a.offset(), a.count(), a.size()) {
                    None => return Err(bad("has no elements, a stride under one, or an end past 2^64".into())),
                    Some(end) if whole && end > view.length() => {
                        return Err(bad("runs past the end of its buffer view".into()));
                    }
                    Some(_) => {}
                },
                None if whole && a.count() > MAX_ZERO_ELEMENTS => {
                    return Err(bad(format!(
                        "has {} elements and no data; at most {MAX_ZERO_ELEMENTS} may be zeros",
                        a.count()
                    )));
                }
                None => {}
            }
            if let Some(sparse) = a.sparse() {
                let (indices, values) = (sparse.indices(), sparse.values());
                if end(
                    &indices.view(),
                    indices.offset(),
                    sparse.count(),
                    indices.index_type().size(),
                )
                .is_none()
                    || end(&values.view(), values.offset(), sparse.count(), a.size()).is_none()
                {
                    return Err(bad(
                        "has sparse values with no elements, a stride under one, or an end past 2^64".into(),
                    ));
                }
            }
            Ok(())
        };

    for mesh in document.meshes() {
        for primitive in mesh.primitives() {
            let corners = primitive.get(&Semantic::Positions).map(|a| a.count());
            let same_count = |a: &gltf::Accessor, used_as: &str| match corners {
                Some(corners) if a.count() != corners => Err(format!(
                    "accessor {} ({used_as}) has {} elements, but POSITION has {corners}",
                    a.index(),
                    a.count()
                )),
                _ => Ok(()),
            };
            for (semantic, a) in primitive.attributes() {
                let used_as = match semantic {
                    Semantic::Positions => "POSITION",
                    Semantic::Normals => "NORMAL",
                    Semantic::Tangents => "TANGENT",
                    Semantic::Colors(_) => "COLOR",
                    Semantic::TexCoords(_) => "TEXCOORD",
                    Semantic::Joints(_) => "JOINTS",
                    Semantic::Weights(_) => "WEIGHTS",
                    _ => continue,
                };
                same_count(&a, used_as)?;
                match semantic {
                    Semantic::Positions | Semantic::Normals => check(&a, used_as, &[Vec3], ANY, true)?,
                    Semantic::TexCoords(_) => check(&a, used_as, &[Vec2], ANY, true)?,
                    Semantic::Tangents => check(&a, used_as, &[Vec4], &[F32], false)?,
                    Semantic::Colors(_) => check(&a, used_as, &[Vec3, Vec4], &[U8, U16, F32], false)?,
                    Semantic::Joints(_) => check(&a, used_as, &[Vec4], &[U8, U16], false)?,
                    _ => check(&a, used_as, &[Vec4], &[U8, U16, F32], false)?,
                }
            }
            if let Some(a) = primitive.indices() {
                check(&a, "indices", &[Scalar], &[U8, U16, U32], false)?;
            }
            for target in primitive.morph_targets() {
                for a in [target.positions(), target.normals(), target.tangents()]
                    .into_iter()
                    .flatten()
                {
                    same_count(&a, "morph target")?;
                    check(&a, "morph target", &[Vec3], ANY, true)?;
                }
            }
        }
    }
    for skin in document.skins() {
        if let Some(a) = skin.inverse_bind_matrices() {
            check(&a, "inverse bind matrices", &[Mat4], &[F32], false)?;
        }
    }
    let json = document.as_json();
    for animation in document.animations() {
        for channel in animation.channels() {
            let sampler = channel.sampler();
            check(&sampler.input(), "key times", &[Scalar], &[F32], false)?;
            let output = sampler.output();
            match json.animations[animation.index()].channels[channel.index()].target.path {
                Checked::Valid(gltf::animation::Property::Translation | gltf::animation::Property::Scale) => {
                    check(&output, "key values", &[Vec3], &[F32], false)?;
                }
                Checked::Valid(gltf::animation::Property::Rotation) => {
                    check(&output, "key values", &[Vec4], NORMALIZED, false)?;
                }
                Checked::Valid(gltf::animation::Property::MorphTargetWeights) => {
                    check(&output, "key values", &[Scalar], NORMALIZED, false)?;
                }
                // Skipped by `read_clips`.
                Checked::Invalid => {}
            }
        }
    }
    Ok(())
}

/// Checks that the nodes form trees, as glTF requires: each node has at
/// most one parent and isn't its own ancestor, and a scene lists only roots,
/// each once. Every walk of the scenes below relies on it: a cycle would
/// never end, and a node with two parents (or a root listed twice) is
/// walked again for each, which grows exponentially with the depth.
fn check_node_tree(document: &gltf::Document) -> Result<(), String> {
    let mut parent: Vec<Option<usize>> = vec![None; document.nodes().len()];
    for node in document.nodes() {
        for child in node.children() {
            if let Some(other) = parent[child.index()].replace(node.index()) {
                return Err(format!(
                    "node {} is a child of both node {other} and node {}",
                    child.index(),
                    node.index()
                ));
            }
        }
    }
    // Up from each node until a root or a node already known to reach one.
    const UNSEEN: u8 = 0;
    const ON_PATH: u8 = 1;
    const REACHES_ROOT: u8 = 2;
    let mut state = vec![UNSEEN; parent.len()];
    let mut path = Vec::new();
    for start in 0..parent.len() {
        let mut at = Some(start);
        while let Some(n) = at.filter(|&n| state[n] != REACHES_ROOT) {
            if state[n] == ON_PATH {
                return Err(format!("node {n} is its own ancestor"));
            }
            state[n] = ON_PATH;
            path.push(n);
            at = parent[n];
        }
        for n in path.drain(..) {
            state[n] = REACHES_ROOT;
        }
    }
    for scene in document.scenes() {
        let mut listed = vec![false; parent.len()];
        for node in scene.nodes() {
            let n = node.index();
            if let Some(p) = parent[n] {
                return Err(format!("scene {} lists node {n}, a child of node {p}", scene.index()));
            }
            if std::mem::replace(&mut listed[n], true) {
                return Err(format!("scene {} lists node {n} twice", scene.index()));
            }
        }
    }
    Ok(())
}

/// Refuses a binary glTF whose header gives a length shorter than the
/// header itself: the gltf crate subtracts without checking (a panic in
/// builds with overflow checks).
fn check_glb_length(name: &str, bytes: &[u8]) -> Result<(), String> {
    if let Some(length) = bytes.strip_prefix(b"glTF").and_then(|rest| rest.get(4..8))
        && u32::from_le_bytes(length.try_into().expect("4 bytes")) < 12
    {
        return Err(format!(
            "{name}: not a glTF file: its header gives a length under 12 bytes"
        ));
    }
    Ok(())
}

fn base64(text: &str) -> Result<Vec<u8>, String> {
    let mut decoder = Base64::with_capacity(text.len());
    decoder.feed(text)?;
    Ok(decoder.finish())
}

/// A base64 decoder fed a piece of the text at a time (an inline buffer
/// decoded in slices): the same bytes as decoding it whole.
pub(super) struct Base64 {
    out: Vec<u8>,
    acc: u32,
    bits: u32,
}

impl Base64 {
    /// For about `chars` characters of text.
    pub(super) fn with_capacity(chars: usize) -> Self {
        Self {
            out: Vec::with_capacity(chars * 3 / 4),
            acc: 0,
            bits: 0,
        }
    }

    /// Decodes the next piece of the text.
    pub(super) fn feed(&mut self, text: &str) -> Result<(), String> {
        let value = |c: u8| match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        };
        for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
            let v = value(c).ok_or("bad base64 in a data URI")?;
            self.acc = self.acc << 6 | u32::from(v);
            self.bits += 6;
            if self.bits >= 8 {
                self.bits -= 8;
                self.out.push((self.acc >> self.bits) as u8);
            }
        }
        Ok(())
    }

    /// The bytes decoded.
    pub(super) fn finish(self) -> Vec<u8> {
        self.out
    }
}

/// A data URI's base64 text; `None` for a URI that isn't a data URI.
pub(super) fn inline_data(uri: &str) -> Option<Result<&str, String>> {
    let rest = uri.strip_prefix("data:")?;
    Some(
        rest.split_once(";base64,")
            .map(|(_, data)| data)
            .ok_or_else(|| "only base64 data URIs are supported".to_string()),
    )
}

/// `at`, or the next character boundary of `text` after it (or its end).
pub(super) fn char_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_percent_decoding() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("AAEC").unwrap(), [0, 1, 2]);
        assert!(base64("a$").is_err());
        assert_eq!(percent_decode("my%20tree.bin"), "my tree.bin");
    }

    #[test]
    fn buffers_are_looked_up_next_to_the_file_with_either_separator() {
        assert_eq!(folder_of("models/tree.gltf"), "models/");
        assert_eq!(folder_of(r"C:\Temp\x\tree.gltf"), r"C:\Temp\x\");
        assert_eq!(folder_of(r"D:\a\crate/../tree.gltf"), r"D:\a\crate/../");
        assert_eq!(folder_of("tree.gltf"), "");
    }

    fn to_base64(bytes: &[u8]) -> String {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut b64 = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
            for i in 0..=chunk.len() {
                b64.push(alphabet[(n >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        while !b64.len().is_multiple_of(4) {
            b64.push('=');
        }
        b64
    }

    /// A PNG of two `pixel`s side by side, as a data URI.
    fn png(pixel: [u8; 4]) -> String {
        let image = image::RgbaImage::from_fn(2, 1, |_, _| image::Rgba(pixel));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        format!("data:image/png;base64,{}", to_base64(&bytes.into_inner()))
    }

    #[test]
    fn masked_materials_load_as_cut_outs() {
        let gltf = triangle_gltf(None).replace(
            r#""materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1, 0, 0, 1], "roughnessFactor": 0.25 } }],"#,
            r#""materials": [{ "alphaMode": "MASK" }, {}],"#,
        );
        let loaded = load("mask.gltf", gltf.as_bytes(), &mut |f| Err(f.to_string()), &|_| false).unwrap();
        assert_eq!(loaded.materials[0].blend, Blend::Cutout);
        assert_eq!(loaded.materials[1].blend, Blend::Opaque);
    }

    #[test]
    fn material_maps_load_with_occlusion_packed_into_red() {
        let gltf = triangle_gltf(None);
        let materials = format!(
            r#""materials": [
                {{ "pbrMetallicRoughness": {{ "metallicRoughnessTexture": {{ "index": 0 }} }},
                   "occlusionTexture": {{ "index": 1 }},
                   "normalTexture": {{ "index": 2, "scale": 0.5 }},
                   "emissiveTexture": {{ "index": 2 }},
                   "alphaMode": "BLEND", "doubleSided": true }},
                {{ "occlusionTexture": {{ "index": 1 }} }}
            ],
            "textures": [{{ "source": 0 }}, {{ "source": 1 }}, {{ "source": 2 }}],
            "images": [{{ "uri": "{}" }}, {{ "uri": "{}" }}, {{ "uri": "{}" }}],"#,
            png([9, 100, 200, 255]),
            png([50, 50, 50, 255]),
            png([128, 128, 255, 255]),
        );
        let gltf = gltf.replace(
            r#""materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1, 0, 0, 1], "roughnessFactor": 0.25 } }],"#,
            &materials,
        );
        let loaded = load("maps.gltf", gltf.as_bytes(), &mut |f| Err(f.to_string()), &|_| false).unwrap();
        let m = &loaded.materials[0];
        assert!(m.blend == Blend::Transparent && m.double_sided);
        assert_eq!(m.normal_strength, 0.5);
        assert_eq!(m.normal_map, m.emissive_map, "one image, decoded once");
        let orm = &loaded.images[m.orm_map.unwrap()];
        assert_eq!(
            &orm.2[..4],
            &[50, 100, 200, 255],
            "occlusion in red, roughness and metalness as they were"
        );
        let only_occlusion = &loaded.images[loaded.materials[1].orm_map.unwrap()];
        assert_eq!(
            &only_occlusion.2[..4],
            &[50, 255, 255, 255],
            "no roughness or metalness map: 1"
        );
        assert_eq!(loaded.images.len(), 3, "normal, ORM and occlusion-only ORM");
    }

    #[test]
    fn image_files_say_where_they_came_from_and_known_ones_are_not_read() {
        let gltf = triangle_gltf(None).replace(
            r#""materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1, 0, 0, 1], "roughnessFactor": 0.25 } }],"#,
            r#""materials": [{ "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } },
                              "normalTexture": { "index": 1 } }],
            "textures": [{ "source": 0 }, { "source": 1 }],
            "images": [{ "uri": "textures/bark%20a.png" }, { "uri": "textures/bark_n.png" }],"#,
        );
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 4]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let mut reads = Vec::new();
        let loaded = load(
            "models/oak.gltf",
            gltf.as_bytes(),
            &mut |f| {
                reads.push(f.to_string());
                Ok(png.get_ref().clone())
            },
            &|source| source == "models/textures/bark a.png",
        )
        .unwrap();
        assert_eq!(reads, ["models/textures/bark_n.png"], "the known one isn't read");
        let m = &loaded.materials[0];
        assert_eq!(
            loaded.image_sources[m.image.unwrap()].as_deref(),
            Some("models/textures/bark a.png")
        );
        assert_eq!(loaded.images[m.image.unwrap()].0, 0, "left empty");
        assert_eq!(loaded.images[m.normal_map.unwrap()].2, [1, 2, 3, 4]);
    }

    /// A model's metallic-roughness and occlusion images in files of their
    /// own, which `ponko cook` merged into the first's file (a KTX2 file
    /// whose `ponkoOrm` names both): the model, uncooked itself, gets that
    /// file in its block format, and the occlusion file isn't read. A note
    /// naming other files is ignored: the merge happens as before.
    #[cfg(feature = "compressed-textures")]
    #[test]
    fn a_cooked_orm_file_stays_compressed_for_an_uncooked_model() {
        use crate::compressed::tests::ktx2_file_with;
        let gltf = triangle_gltf(None).replace(
            r#""materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1, 0, 0, 1], "roughnessFactor": 0.25 } }],"#,
            r#""materials": [{ "pbrMetallicRoughness": { "metallicRoughnessTexture": { "index": 0 } },
                              "occlusionTexture": { "index": 1 } }],
            "textures": [{ "source": 0 }, { "source": 1 }],
            "images": [{ "uri": "textures/rock_mr.png" }, { "uri": "./textures/rock_ao.png" }],"#,
        );
        let ao = {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(4, 4, image::Rgba([77, 0, 0, 255]))
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            png.into_inner()
        };
        let load_with = |note: &str| {
            let block = vec![0u8; 16];
            let mr = ktx2_file_with(
                Some(ktx2::Format::BC7_UNORM_BLOCK),
                4,
                4,
                &[block],
                false,
                &[("ponkoOrm", note)],
            );
            let mut reads = Vec::new();
            let loaded = load_for(
                "models/rock.gltf",
                gltf.as_bytes(),
                &mut |f| {
                    reads.push(f.to_string());
                    match f {
                        "models/textures/rock_mr.png" => Ok(mr.clone()),
                        "models/textures/rock_ao.png" => Ok(ao.clone()),
                        other => Err(format!("no {other}")),
                    }
                },
                &|_| false,
                GpuFormats::ALL,
                &Arc::default(),
            )
            .unwrap();
            let orm = loaded.materials[0].orm_map.unwrap();
            (loaded.blocks[orm].is_some(), reads)
        };
        let (compressed, reads) = load_with("rock_mr.png|rock_ao.png");
        assert!(compressed, "the cooked file, in its blocks");
        assert_eq!(reads, ["models/textures/rock_mr.png"], "the occlusion isn't read");
        let (compressed, reads) = load_with("rock_mr.png|other_ao.png");
        assert!(!compressed, "merged on the CPU");
        assert_eq!(
            reads,
            ["models/textures/rock_mr.png", "models/textures/rock_ao.png"],
            "each file read once"
        );
    }

    /// Some programs write `./` before a file's name, or a way up through
    /// the parent folder: the file is found on the disk and in a pack, whose
    /// names have neither.
    #[test]
    fn files_named_with_a_dot_in_front_are_found_loose_and_in_a_pack() {
        let gltf = triangle_gltf(Some("./tri.bin")).replace(
            r#""materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1, 0, 0, 1], "roughnessFactor": 0.25 } }],"#,
            r#""materials": [{ "name": "rock", "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } },
                              "normalTexture": { "index": 1 } }],
            "textures": [{ "source": 0 }, { "source": 1 }],
            "images": [{ "uri": "./textures/rock.png" }, { "uri": "../shared/./rock_n.png" }],"#,
        );
        let png = |size| {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbaImage::new(size, size)
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            png.into_inner()
        };
        let (color, normal) = (png(2), png(4));
        let mut triangle = Vec::new();
        for v in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            v.iter().for_each(|c| triangle.extend(c.to_le_bytes()));
        }
        let files: [(&str, &[u8], bool); 4] = [
            ("models/rock.gltf", gltf.as_bytes(), true),
            ("models/textures/rock.png", &color, false),
            ("models/tri.bin", &triangle, true),
            ("shared/rock_n.png", &normal, false),
        ];
        let dir = std::env::temp_dir().join(format!("ponko-gltf-dot-{}", std::process::id()));
        for (name, bytes, _) in files {
            let file = dir.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
        let game = || crate::game::Game::new("dot", 1, 1).hot_reload(false);
        let check = |ctx: &mut crate::ctx::Ctx, model: &str| {
            ctx.gfx.try_load_mesh(model).unwrap();
            let materials = ctx.gfx.loaded_materials("rock");
            let (color, normal) = (materials[0].1.texture.unwrap(), materials[0].1.normal_map.unwrap());
            assert_eq!((color.width(), normal.width()), (2, 4), "{model}");
        };
        let loose = dir.join("models/rock.gltf");
        game().run_headless_with(0, |ctx| check(ctx, loose.to_str().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
        let pack = crate::assets::pack::write_for_test(&files);
        game().run_headless_with(0, |ctx| {
            ctx.assets
                .add_source(crate::assets::PackSource::from_bytes("assets.pack", pack).unwrap());
            check(ctx, "models/rock.gltf");
        });
    }

    #[test]
    fn inline_images_have_no_source() {
        let loaded = load(
            "t.gltf",
            triangle_gltf(None).as_bytes(),
            &mut |f| Err(f.to_string()),
            &|_| true,
        )
        .unwrap();
        assert!(loaded.image_sources.is_empty());
    }

    /// A one-triangle .gltf under a node that moves it up by 2 and mirrors
    /// x; its buffer inline, or in `file` next to it.
    fn triangle_gltf(file: Option<&str>) -> String {
        let mut bytes = Vec::new();
        for v in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for c in v {
                bytes.extend(c.to_le_bytes());
            }
        }
        let b64 = to_base64(&bytes);
        let uri = file.map_or(format!("data:application/octet-stream;base64,{b64}"), str::to_string);
        format!(
            r#"{{
            "asset": {{ "version": "2.0" }},
            "scene": 0,
            "scenes": [{{ "nodes": [0] }}],
            "nodes": [{{ "mesh": 0, "translation": [0, 2, 0], "scale": [-1, 1, 1] }}],
            "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "material": 0 }}] }}],
            "materials": [{{ "pbrMetallicRoughness": {{ "baseColorFactor": [1, 0, 0, 1], "roughnessFactor": 0.25 }} }}],
            "buffers": [{{ "byteLength": 36, "uri": "{uri}" }}],
            "bufferViews": [{{ "buffer": 0, "byteLength": 36 }}],
            "accessors": [{{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                            "min": [0, 0, 0], "max": [1, 1, 0] }}]
        }}"#
        )
    }

    #[test]
    fn a_child_turned_in_an_unevenly_scaled_parent_looks_the_same_in_a_scene_and_in_one_mesh() {
        let nodes = r#""nodes": [
            { "children": [1, 3, 4], "scale": [1, 3, 0.5], "translation": [5, 0, 0] },
            { "children": [2], "mesh": 0, "rotation": [0, 0, 0.6, 0.8], "translation": [1, 1, 0] },
            { "mesh": 0, "rotation": [0.6, 0, 0, 0.8], "translation": [0, 2, 1], "scale": [-1, 1, 2] },
            { "mesh": 0, "translation": [0, 0, 4] },
            { "mesh": 0, "translation": [0, 0, 6] }],"#;
        let gltf = triangle_gltf(None).replace(
            r#""nodes": [{ "mesh": 0, "translation": [0, 2, 0], "scale": [-1, 1, 1] }],"#,
            nodes,
        );
        assert!(gltf.contains(nodes));
        let whole = load("slant.gltf", gltf.as_bytes(), &mut |f| Err(f.to_string()), &|_| false).unwrap();
        let scene = scene_of("slant.gltf", gltf.as_bytes());
        let corners = scene_corners(&scene);
        assert_eq!((whole.data.positions.len(), corners.len()), (12, 12));
        for at in &corners {
            assert!(whole.data.positions.iter().any(|p| p.distance(*at) < 1e-4), "{at}");
        }
        let shared: Vec<_> = scene.nodes.iter().map(|n| n.same_mesh_as).collect();
        assert_eq!(
            shared,
            [None, None, None, None, Some(3)],
            "only a slant needs a mesh of its own"
        );
    }

    fn scene_of(name: &str, bytes: &[u8]) -> LoadedNodes {
        let settings = Arc::new(ModelSettings::default());
        load_nodes(
            name,
            bytes,
            &mut |f| Err(f.to_string()),
            &|_| false,
            GpuFormats::default(),
            &settings,
        )
        .unwrap()
    }

    /// Where a scene's entities put the corners of their meshes.
    fn scene_corners(scene: &LoadedNodes) -> Vec<Vec3> {
        let mut world: Vec<Transform3D> = Vec::new();
        let mut out = Vec::new();
        for node in &scene.nodes {
            let at = node
                .parent
                .map_or(node.local, |p| crate::attach::compose3d(&world[p], &node.local));
            world.push(at);
            if let Some(mesh) = &node.mesh {
                out.extend(mesh.data.positions.iter().map(|p| at.matrix().transform_point3(*p)));
            }
        }
        out
    }

    #[test]
    fn strips_and_fans_become_triangle_lists_with_the_same_winding() {
        use gltf::mesh::Mode;
        // A strip of four triangles: every other one swaps its first two
        // corners, so all of them face the same way.
        assert_eq!(
            triangle_list(Mode::TriangleStrip, vec![0, 1, 2, 3, 4, 5]),
            [0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5]
        );
        // A fan around corner 0.
        assert_eq!(
            triangle_list(Mode::TriangleFan, vec![0, 1, 2, 3, 4]),
            [1, 2, 0, 2, 3, 0, 3, 4, 0]
        );
        assert_eq!(triangle_list(Mode::Triangles, vec![0, 1, 2]), [0, 1, 2]);
        // Too few corners for a triangle: none.
        assert!(triangle_list(Mode::TriangleStrip, vec![0, 1]).is_empty());
        assert!(triangle_list(Mode::TriangleFan, Vec::new()).is_empty());
    }

    #[test]
    fn strip_and_fan_primitives_are_drawn_and_points_are_not() {
        for (mode, triangles) in [(5, 1), (6, 1), (4, 1), (0, 0), (1, 0)] {
            let gltf = triangle_gltf(None).replace(
                r#""attributes": { "POSITION": 0 }, "material": 0"#,
                &format!(r#""attributes": {{ "POSITION": 0 }}, "material": 0, "mode": {mode}"#),
            );
            let loaded = load("modes.gltf", gltf.as_bytes(), &mut |f| Err(f.to_string()), &|_| false);
            let indices = loaded.map_or(0, |l| l.data.indices.len());
            assert_eq!(indices, triangles * 3, "mode {mode}");
        }
    }

    #[test]
    fn a_gltf_file_loads_placed_by_its_node_with_its_material() {
        let loaded = load(
            "tri.gltf",
            triangle_gltf(None).as_bytes(),
            &mut |f| Err(f.to_string()),
            &|_| false,
        )
        .unwrap();
        let data = &loaded.data;
        assert_eq!(
            data.positions,
            vec![
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(-1.0, 2.0, 0.0),
                Vec3::new(0.0, 3.0, 0.0)
            ]
        );
        // Mirrored: the winding is swapped so the computed normal (+Z) faces front.
        assert_eq!(data.indices, vec![0, 2, 1]);
        let [a, b, c] = [0, 2, 1].map(|i| data.positions[i]);
        assert!((b - a).cross(c - a).dot(data.normals[0]) > 0.0);
        assert_eq!(loaded.parts, vec![(0..3, 0)]);
        let m = &loaded.materials[0];
        assert!((m.color.r - 1.0).abs() < 1e-5 && m.color.g == 0.0);
        assert_eq!((m.roughness, m.metallic), (0.25, 1.0), "metallic defaults to 1 in glTF");
    }

    /// Two meshes on two nodes: "face" has targets "smile" and "blink"
    /// (named in its extras, with default weights), "lid" (scaled 2x, its
    /// own material) only "blink".
    fn morph_gltf() -> String {
        let mut bytes = Vec::new();
        let floats = |bytes: &mut Vec<u8>, v: &[f32]| v.iter().for_each(|f| bytes.extend(f.to_le_bytes()));
        floats(&mut bytes, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]); // corners
        floats(&mut bytes, &[0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0]); // all up 1
        floats(&mut bytes, &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]); // corner 0 +x
        let accessor = |at: usize| {
            format!(
                r#"{{ "bufferView": 0, "byteOffset": {}, "componentType": 5126, "count": 3, "type": "VEC3",
                      "min": [0, 0, 0], "max": [1, 1, 0] }}"#,
                at * 36
            )
        };
        format!(
            r#"{{
            "asset": {{ "version": "2.0" }},
            "scene": 0,
            "scenes": [{{ "nodes": [0, 1] }}],
            "nodes": [{{ "mesh": 0 }}, {{ "mesh": 1, "scale": [2, 2, 2] }}],
            "meshes": [
                {{ "name": "face", "weights": [0.5, 0.0], "extras": {{ "targetNames": ["smile", "blink"] }},
                   "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "material": 0,
                                    "targets": [{{ "POSITION": 1 }}, {{ "POSITION": 2 }}] }}] }},
                {{ "name": "lid", "extras": {{ "targetNames": ["blink"] }},
                   "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "material": 1,
                                    "targets": [{{ "POSITION": 2 }}] }}] }}
            ],
            "materials": [{{}}, {{}}],
            "buffers": [{{ "byteLength": 108, "uri": "data:application/octet-stream;base64,{}" }}],
            "bufferViews": [{{ "buffer": 0, "byteLength": 108 }}],
            "accessors": [{}, {}, {}]
        }}"#,
            to_base64(&bytes),
            accessor(0),
            accessor(1),
            accessor(2),
        )
    }

    #[test]
    fn morph_only_gltf_channels_sample_all_interpolations_and_frame_metadata() {
        use crate::anim::{MorphWeights, Skeleton};
        for (frames_key, targets_key) in [("ponkoMorphFrames", "ponkoAnimatedTargets")] {
            for (mode, values, expected) in [
                ("LINEAR", vec![0., 0.2, 1., 0.6], [0.5, 0.4]),
                ("STEP", vec![0., 0.2, 1., 0.6], [0., 0.2]),
                // key-major in/value/out triples, with each tuple's target values interleaved.
                (
                    "CUBICSPLINE",
                    vec![0., 0., 0., 0.2, 4., 0., 0., 0., 0., 0.6, 0., 0.],
                    [1., 0.4],
                ),
            ] {
                let mut doc: serde_json::Value = serde_json::from_str(&morph_gltf()).unwrap();
                let mut bytes = Vec::new();
                for v in [0f32, 2.].into_iter().chain(values) {
                    bytes.extend(v.to_le_bytes());
                }
                doc["buffers"].as_array_mut().unwrap().push(serde_json::json!({"byteLength":bytes.len(),"uri":format!("data:application/octet-stream;base64,{}",to_base64(&bytes))}));
                doc["bufferViews"]
                    .as_array_mut()
                    .unwrap()
                    .push(serde_json::json!({"buffer":1,"byteLength":bytes.len()}));
                doc["accessors"].as_array_mut().unwrap().extend([
                serde_json::json!({"bufferView":1,"componentType":5126,"count":2,"type":"SCALAR","min":[0.],"max":[2.]}),
                serde_json::json!({"bufferView":1,"byteOffset":8,"componentType":5126,"count":(bytes.len()-8)/4,"type":"SCALAR"})]);
                doc["animations"] = serde_json::json!([{"name":"face","samplers":[{"input":3,"output":4,"interpolation":mode}],"channels":[{"sampler":0,"target":{"node":0,"path":"weights"}}]}]);
                doc["meshes"][0]["extras"][frames_key] = serde_json::json!([
                {"channel":0,"target":1,"weight":0.5},{"channel":0,"target":0,"weight":1.}]);
                doc["animations"][0]["extras"][targets_key] = serde_json::json!(["smile"]);
                let loaded = load("face.gltf", doc.to_string().as_bytes(), &mut |f| Err(f.into()), &|_| {
                    false
                })
                .unwrap();
                assert_eq!(loaded.data.morph_frames.len(), 2);
                let mut skeleton = Skeleton::from_shared(loaded.skin.unwrap().joints);
                loaded.clips[0].sample(1., &mut skeleton);
                let mut weights = MorphWeights(vec![0., 0.]);
                let names: Vec<_> = loaded.data.morph_targets.iter().map(|t| t.name.clone()).collect();
                skeleton.write_morph_weights(&names, &mut weights);
                for (name, value) in [("smile", expected[0]), ("blink", 0.)] {
                    assert!(
                        (weights.get(names.iter().position(|n| n == name).unwrap()) - value).abs() < 1e-6,
                        "{mode} {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn morph_targets_merge_by_name_and_follow_their_node() {
        let loaded = load(
            "face.gltf",
            morph_gltf().as_bytes(),
            &mut |f| Err(f.to_string()),
            &|_| false,
        )
        .unwrap();
        let data = &loaded.data;
        assert!(data.check().is_ok());
        assert_eq!(data.positions.len(), 6);
        let names: Vec<&str> = data.morph_targets.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names.len(), 2, "one \"blink\" for both meshes: {names:?}");
        let target = |name: &str| data.morph_targets.iter().position(|t| t.name == name).unwrap();
        let (smile, blink) = (target("smile"), target("blink"));
        assert_eq!(loaded.morph_defaults[smile], 0.5);
        assert_eq!(loaded.morph_defaults[blink], 0.0);
        // The face's corners: those its material's part draws.
        let (range, _) = loaded.parts.iter().find(|(_, m)| *m == 0).unwrap();
        let face: Vec<usize> = data.indices[range.start as usize..range.end as usize]
            .iter()
            .map(|&i| i as usize)
            .collect();
        for &i in &face {
            assert_eq!(
                data.morph_targets[smile].positions[i],
                Vec3::Y,
                "the face's smile lifts it"
            );
        }
        // Corner 0 of each mesh (at the origin) moves +x in "blink": by 2
        // on the scaled lid.
        let blinks: Vec<Vec3> = data.morph_targets[blink]
            .positions
            .iter()
            .copied()
            .filter(|d| *d != Vec3::ZERO)
            .collect();
        assert_eq!(blinks.len(), 2);
        assert!(blinks.contains(&Vec3::X) && blinks.contains(&(2.0 * Vec3::X)));
        // The lid has no smile.
        let smiling = data.morph_targets[smile]
            .positions
            .iter()
            .filter(|d| **d != Vec3::ZERO)
            .count();
        assert_eq!(smiling, 3);
        assert_eq!(data.morph_targets[smile].normals.len(), 6, "normals padded with zeros");
    }

    #[test]
    fn unnamed_morph_targets_are_named_after_their_mesh() {
        let gltf = morph_gltf().replace(r#""extras": { "targetNames": ["smile", "blink"] },"#, "");
        let loaded = load("face.gltf", gltf.as_bytes(), &mut |f| Err(f.to_string()), &|_| false).unwrap();
        let mut names: Vec<&str> = loaded.data.morph_targets.iter().map(|t| t.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["blink", "face.0", "face.1"]);
    }

    #[test]
    fn a_second_uv_set_loads_for_shaders() {
        let mut bytes = Vec::new();
        for c in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bytes.extend(c.to_le_bytes());
        }
        for c in [0.5f32, 7.0, 1.5, 7.0, 2.5, 7.0] {
            bytes.extend(c.to_le_bytes());
        }
        let b64 = to_base64(&bytes);
        let text = format!(
            r#"{{
            "asset": {{ "version": "2.0" }},
            "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0, "TEXCOORD_1": 1 }} }}] }}],
            "nodes": [{{ "mesh": 0 }}], "scenes": [{{ "nodes": [0] }}], "scene": 0,
            "buffers": [{{ "byteLength": 60, "uri": "data:application/octet-stream;base64,{b64}" }}],
            "bufferViews": [{{ "buffer": 0, "byteLength": 36 }}, {{ "buffer": 0, "byteOffset": 36, "byteLength": 24 }}],
            "accessors": [{{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] }},
                          {{ "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" }}]
        }}"#
        );
        let loaded = load("uv1.gltf", text.as_bytes(), &mut |f| Err(f.to_string()), &|_| false).unwrap();
        assert_eq!(
            loaded.data.uvs1,
            vec![Vec2::new(0.5, 7.0), Vec2::new(1.5, 7.0), Vec2::new(2.5, 7.0)]
        );
        assert!(
            loaded.data.uvs.iter().all(|uv| *uv == Vec2::ZERO),
            "no first set: zeros"
        );
        let plain = load(
            "tri.gltf",
            triangle_gltf(None).as_bytes(),
            &mut |f| Err(f.to_string()),
            &|_| false,
        )
        .unwrap();
        assert_eq!(plain.data.uvs1, vec![Vec2::ZERO; 3], "none: zeros");
    }

    /// A skinned .gltf: an "Armature" node over two joints ("root", and
    /// "tip" one up), a triangle skinned to them, and a plain triangle
    /// under "tip".
    fn skinned_gltf() -> String {
        let mut bytes = Vec::new();
        let floats = |bytes: &mut Vec<u8>, v: &[f32]| v.iter().for_each(|c| bytes.extend(c.to_le_bytes()));
        // 0: positions (36 bytes)
        floats(&mut bytes, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        // 36: joints, u8 x 4 per corner (12 bytes)
        bytes.extend([0u8, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0]);
        // 48: weights (48 bytes): unnormalized on the first corner
        floats(
            &mut bytes,
            &[1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        );
        // 96: inverse binds (128 bytes): root at the origin, tip at y 1
        let identity = Mat4::IDENTITY.to_cols_array();
        let tip = Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)).to_cols_array();
        floats(&mut bytes, &identity);
        floats(&mut bytes, &tip);
        let b64 = to_base64(&bytes);
        format!(
            r#"{{
            "asset": {{ "version": "2.0" }},
            "scene": 0,
            "scenes": [{{ "nodes": [0, 3] }}],
            "nodes": [
                {{ "name": "Armature", "children": [1], "scale": [2, 2, 2] }},
                {{ "name": "root", "children": [2] }},
                {{ "name": "tip", "translation": [0, 1, 0], "children": [4] }},
                {{ "name": "body", "mesh": 0, "skin": 0, "translation": [50, 0, 0] }},
                {{ "name": "cup", "mesh": 1 }}
            ],
            "skins": [{{ "joints": [1, 2], "inverseBindMatrices": 3 }}],
            "meshes": [
                {{ "primitives": [{{ "attributes": {{ "POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2 }} }}] }},
                {{ "primitives": [{{ "attributes": {{ "POSITION": 0 }} }}] }}
            ],
            "buffers": [{{ "byteLength": 224, "uri": "data:application/octet-stream;base64,{b64}" }}],
            "bufferViews": [
                {{ "buffer": 0, "byteLength": 36 }},
                {{ "buffer": 0, "byteOffset": 36, "byteLength": 12 }},
                {{ "buffer": 0, "byteOffset": 48, "byteLength": 48 }},
                {{ "buffer": 0, "byteOffset": 96, "byteLength": 128 }}
            ],
            "accessors": [
                {{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] }},
                {{ "bufferView": 1, "componentType": 5121, "count": 3, "type": "VEC4" }},
                {{ "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4" }},
                {{ "bufferView": 3, "componentType": 5126, "count": 2, "type": "MAT4" }}
            ]
        }}"#
        )
    }

    #[test]
    fn animations_map_node_indices_to_preorder_joints() {
        // Separate inline buffer for two times and two translation values.
        let bytes: Vec<u8> = [0.0f32, 2.0, 0.0, 1.0, 0.0, 0.0, 3.0, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let mut text = skinned_gltf();
        text = text.replace("\"buffers\": [", &format!(r#""animations": [{{ "name": "rise", "samplers": [{{ "input": 4, "output": 5, "interpolation": "LINEAR" }}], "channels": [{{ "sampler": 0, "target": {{ "node": 4, "path": "translation" }} }}] }}],
            "buffers": [{{ "byteLength": 32, "uri": "data:application/octet-stream;base64,{}" }},"#, to_base64(&bytes)));
        // Existing views refer to the old buffer, now index 1.
        text = text.replace("\"buffer\": 0", "\"buffer\": 1");
        // Append views and accessors so existing mesh indices stay unchanged.
        text = text.replace(r#"{ "buffer": 1, "byteOffset": 96, "byteLength": 128 }"#, r#"{ "buffer": 1, "byteOffset": 96, "byteLength": 128 }, { "buffer": 0, "byteLength": 8 }, { "buffer": 0, "byteOffset": 8, "byteLength": 24 }"#);
        text = text.replace(r#"{ "bufferView": 3, "componentType": 5126, "count": 2, "type": "MAT4" }"#, r#"{ "bufferView": 3, "componentType": 5126, "count": 2, "type": "MAT4" }, { "bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [2] }, { "bufferView": 5, "componentType": 5126, "count": 2, "type": "VEC3" }"#);
        let loaded = load("animated.gltf", text.as_bytes(), &mut |f| Err(f.into()), &|_| false).unwrap();
        let clip = &loaded.clips[0];
        assert_eq!(clip.name(), "rise");
        assert_eq!(clip.duration(), 2.0);
        assert_eq!((clip.tracks()[0].joint, clip.tracks()[0].name.as_str()), (3, "cup"));
        assert_eq!(clip.tracks()[0].translation.as_ref().unwrap().times(), &[0.0, 2.0]);
        let mut skeleton = super::super::Skeleton::from_shared(loaded.skin.unwrap().joints);
        assert!(skeleton.shares_joints(clip.source_joints()));
        clip.sample(1.0, &mut skeleton);
        assert_eq!(skeleton.pose[3].position, Vec3::Y * 2.0);
        assert_eq!(skeleton.pose[0].scale, Vec3::splat(2.0));
    }

    #[test]
    fn channels_with_bad_key_times_are_repaired_or_left_out() {
        // One animation per set of times, each moving node 4 along x by its key's number.
        let cases = [
            [0.0f32, 0.5, 1.0, 1.5],
            [0.0, 0.5, 0.5, 1.0],
            [0.0, 1.0, 0.5, 2.0],
            [-1.0, 0.0, 1.0, 2.0],
        ];
        let mut bytes: Vec<u8> = Vec::new();
        let (mut animations, mut views, mut accessors) = (Vec::new(), String::new(), String::new());
        for key in 0..4 {
            bytes.extend([key as f32, 0.0, 0.0].into_iter().flat_map(f32::to_le_bytes));
        }
        views += r#", { "buffer": 0, "byteLength": 48 }"#;
        accessors += r#", { "bufferView": 4, "componentType": 5126, "count": 4, "type": "VEC3" }"#;
        for (i, times) in cases.iter().enumerate() {
            views += &format!(
                r#", {{ "buffer": 0, "byteOffset": {}, "byteLength": 16 }}"#,
                bytes.len()
            );
            accessors += &format!(
                r#", {{ "bufferView": {}, "componentType": 5126, "count": 4, "type": "SCALAR", "min": [-1], "max": [2] }}"#,
                i + 5
            );
            animations.push(format!(
                r#"{{ "name": "clip{i}", "samplers": [{{ "input": {}, "output": 4 }}],
                "channels": [{{ "sampler": 0, "target": {{ "node": 4, "path": "translation" }} }}] }}"#,
                i + 5
            ));
            bytes.extend(times.iter().flat_map(|t| t.to_le_bytes()));
        }
        let text = skinned_gltf()
            .replace("\"buffer\": 0", "\"buffer\": 1")
            .replace(
                "\"buffers\": [",
                &format!(
                    r#""animations": [{}], "buffers": [{{ "byteLength": {}, "uri": "data:application/octet-stream;base64,{}" }},"#,
                    animations.join(","),
                    bytes.len(),
                    to_base64(&bytes)
                ),
            )
            .replace(r#""byteOffset": 96, "byteLength": 128 }"#, &format!(r#""byteOffset": 96, "byteLength": 128 }}{views}"#))
            .replace(r#""type": "MAT4" }"#, &format!(r#""type": "MAT4" }}{accessors}"#));
        let loaded = load("bad.gltf", text.as_bytes(), &mut |f| Err(f.into()), &|_| false).unwrap();
        assert_eq!(loaded.data.positions.len(), 6, "the meshes load");
        let track = |clip: usize| loaded.clips[clip].tracks().first().and_then(|t| t.translation.as_ref());
        assert_eq!(track(0).unwrap().times(), &cases[0]);
        let repaired = track(1).unwrap();
        assert_eq!(repaired.times(), &[0.0, 0.5, 1.0]);
        let x: Vec<f32> = repaired.values().iter().map(|v| v.x).collect();
        assert_eq!(x, [0.0, 2.0, 3.0], "the last key of a time stays");
        assert!(track(2).is_none() && track(3).is_none());
        assert_eq!(loaded.warnings.len(), 3, "{:?}", loaded.warnings);
        for (warning, clip) in loaded.warnings.iter().zip(1..) {
            let at = format!("bad.gltf: animation {clip} \"clip{clip}\", node 4");
            assert!(warning.starts_with(&at), "{warning}");
        }
    }

    /// The nodes that move a corner, with their weights.
    fn influences(skin: &LoadedSkin, data: &MeshData, corner: usize) -> Vec<(u16, f32)> {
        let slots = data.joints[corner].map(|slot| skin.slots[slot as usize]);
        let all = slots.into_iter().zip(data.weights[corner]);
        all.filter(|&(_, weight)| weight != 0.0).collect()
    }

    #[test]
    fn skinned_files_keep_their_nodes_as_joints() {
        let loaded = load(
            "skin.gltf",
            skinned_gltf().as_bytes(),
            &mut |f| Err(f.to_string()),
            &|_| false,
        )
        .unwrap();
        let skin = loaded.skin.expect("a skinned file has a skeleton");
        let names: Vec<&str> = skin.joints.iter().map(|j| j.name.as_str()).collect();
        assert_eq!(
            names,
            ["Armature", "root", "tip", "cup", "body"],
            "every node, parents first"
        );
        let parents: Vec<Option<usize>> = skin.joints.iter().map(|j| j.parent).collect();
        assert_eq!(parents, [None, Some(0), Some(1), Some(2), None]);
        assert_eq!(skin.joints[2].rest.position, Vec3::Y);
        // Slots: cup's own node for the plain triangle, which comes first in
        // the file, bound where cup sits at rest (scaled by 2, up 2), then
        // root and tip from the skin.
        assert_eq!(skin.slots, [3, 1, 2]);
        assert_eq!(skin.inverse_binds[2], Mat4::from_translation(-Vec3::Y));
        let cup_rest = Mat4::from_scale(Vec3::splat(2.0)) * Mat4::from_translation(Vec3::Y);
        assert!(skin.inverse_binds[0].abs_diff_eq(cup_rest.inverse(), 1e-6));
        let data = &loaded.data;
        assert_eq!(data.joints.len(), 6);
        // The plain one is placed by its node, all on its own slot.
        assert!(data.positions[1].abs_diff_eq(Vec3::new(2.0, 2.0, 0.0), 1e-6));
        assert_eq!(data.joints[..3], [[0; 4]; 3]);
        assert_eq!(data.weights[..3], [[1.0, 0.0, 0.0, 0.0]; 3]);
        // The skinned triangle stays where it was bound (its node's move
        // is ignored, as glTF says); weights add up to 1.
        assert_eq!(data.positions[3..], [Vec3::ZERO, Vec3::X, Vec3::Y]);
        assert_eq!(influences(&skin, data, 3), [(1, 0.5), (2, 0.5)]);
        assert_eq!(influences(&skin, data, 5), [(2, 1.0)]);
    }

    #[test]
    fn the_four_strongest_influences_of_all_sets_are_kept() {
        // The first set again as the second, its joints in another order,
        // and weights for three corners in a buffer of their own.
        let mut bytes: Vec<u8> = Vec::new();
        for w in [[0.1f32, 0.2, 0.3, 0.1], [1.0, 0.0, 0.0, 0.0], [0.5, 0.0, 0.0, 0.0]] {
            bytes.extend(w.into_iter().flat_map(f32::to_le_bytes));
        }
        for w in [[0.4f32, 0.05, 0.0, 0.0], [0.0; 4], [1.5, 0.0, 0.0, 0.0]] {
            bytes.extend(w.into_iter().flat_map(f32::to_le_bytes));
        }
        // JOINTS_0 is [0, 1, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0].
        bytes.extend([1u8, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        let text = skinned_gltf()
            .replace(
                r#""WEIGHTS_0": 2 }"#,
                r#""WEIGHTS_0": 4, "JOINTS_1": 6, "WEIGHTS_1": 5 }"#,
            )
            .replace("\"buffer\": 0", "\"buffer\": 1")
            .replace(
                "\"buffers\": [",
                &format!(
                    r#""buffers": [{{ "byteLength": 108, "uri": "data:application/octet-stream;base64,{}" }},"#,
                    to_base64(&bytes)
                ),
            )
            .replace(
                r#""byteOffset": 96, "byteLength": 128 }"#,
                r#""byteOffset": 96, "byteLength": 128 },
                { "buffer": 0, "byteLength": 48 },
                { "buffer": 0, "byteOffset": 48, "byteLength": 48 },
                { "buffer": 0, "byteOffset": 96, "byteLength": 12 }"#,
            )
            .replace(
                r#""type": "MAT4" }"#,
                r#""type": "MAT4" },
                { "bufferView": 4, "componentType": 5126, "count": 3, "type": "VEC4" },
                { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4" },
                { "bufferView": 6, "componentType": 5121, "count": 3, "type": "VEC4" }"#,
            );
        let loaded = load("eight.gltf", text.as_bytes(), &mut |f| Err(f.into()), &|_| false).unwrap();
        let (skin, data) = (loaded.skin.unwrap(), loaded.data);
        // The skinned triangle is the second one of the file.
        // 0.4 (set 1), 0.3, 0.2 and a 0.1 stay; the other 0.1 and 0.05 go.
        let first = influences(&skin, &data, 3);
        assert_eq!(first.len(), 4);
        for ((node, got), (joint, want)) in first.iter().zip([(2, 0.4), (1, 0.3), (2, 0.2), (1, 0.1)]) {
            assert!(*node == joint && (got - want).abs() < 1e-6, "{first:?}");
        }
        assert_eq!(influences(&skin, &data, 4), [(1, 1.0)]);
        assert_eq!(influences(&skin, &data, 5), [(1, 0.75), (2, 0.25)]);
    }

    #[test]
    fn files_without_skins_have_no_joints() {
        let loaded = load(
            "tri.gltf",
            triangle_gltf(None).as_bytes(),
            &mut |f| Err(f.to_string()),
            &|_| false,
        )
        .unwrap();
        assert!(loaded.skin.is_none() && loaded.data.joints.is_empty());
    }

    #[test]
    fn missing_files_and_junk_are_errors() {
        assert!(load("junk.glb", b"not a gltf", &mut |_| Ok(vec![]), &|_| false).is_err());
        let external = triangle_gltf(Some("my%20tri.bin"));
        let err = load(
            "models/tri.gltf",
            external.as_bytes(),
            &mut |f| Err(format!("no {f}")),
            &|_| false,
        )
        .err()
        .unwrap();
        assert_eq!(err, "no models/my tri.bin");
    }

    /// The cooked two-material ball of `tests/fixtures/cook-lods` (three
    /// levels of detail), its JSON changed by `edit`.
    fn cooked_ball(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cook-lods/cooked/ball.glb");
        let bytes = std::fs::read(path).unwrap();
        let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let mut json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
        edit(&mut json);
        let mut text = serde_json::to_vec(&json).unwrap();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let bin = &bytes[20 + len..];
        let mut out = b"glTF".to_vec();
        out.extend(2u32.to_le_bytes());
        out.extend(((12 + 8 + text.len() + bin.len()) as u32).to_le_bytes());
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(text);
        out.extend(bin);
        out
    }

    fn load_ball(bytes: &[u8]) -> Result<Loaded, String> {
        load("ball.glb", bytes, &mut |n| Err(format!("no {n}")), &|_| false)
    }

    #[test]
    fn cooked_levels_are_read_per_material_with_their_errors() {
        let loaded = load_ball(&cooked_ball(|_| {})).unwrap();
        assert_eq!(loaded.levels.len(), 3);
        let json = gltf_json_of(&cooked_ball(|_| {}));
        let errors = |p: usize| -> Vec<f32> {
            json["meshes"][0]["primitives"][p]["extensions"]["PONKO_lod"]["errors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e.as_f64().unwrap() as f32)
                .collect()
        };
        let (top, bottom) = (errors(0), errors(1));
        let mut before = loaded.data.indices.len();
        for (k, level) in loaded.levels.iter().enumerate() {
            // Both materials, in the full mesh's order, covering the indices.
            let materials: Vec<usize> = level.parts.iter().map(|(_, m)| *m).collect();
            assert_eq!(materials, loaded.parts.iter().map(|(_, m)| *m).collect::<Vec<_>>());
            assert_eq!(level.parts[0].1, loaded.parts[0].1);
            assert_eq!(level.parts.last().unwrap().0.end as usize, level.indices.len());
            assert!(
                level
                    .indices
                    .iter()
                    .all(|&i| (i as usize) < loaded.data.positions.len())
            );
            // Each material's triangles come from its own corners.
            for ((range, _), (full, _)) in level.parts.iter().zip(&loaded.parts) {
                let own: std::collections::HashSet<u32> = loaded.data.indices[full.start as usize..full.end as usize]
                    .iter()
                    .copied()
                    .collect();
                assert!(
                    level.indices[range.start as usize..range.end as usize]
                        .iter()
                        .all(|i| own.contains(i))
                );
            }
            assert!(
                level.indices.len() * 10 <= before * 6,
                "level {k}: {before} -> {}",
                level.indices.len()
            );
            before = level.indices.len();
            // The file's error is its worst primitive's (its node isn't scaled).
            assert!(
                (level.error - top[k].max(bottom[k])).abs() < 1e-6,
                "level {k}: {}",
                level.error
            );
        }
        // load_mesh's own data is the full mesh as before.
        assert_eq!(loaded.data.indices.len(), 2 * 3312);
    }

    /// The JSON chunk of a GLB.
    fn gltf_json_of(bytes: &[u8]) -> serde_json::Value {
        let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        serde_json::from_slice(&bytes[20..20 + len]).unwrap()
    }

    #[test]
    fn a_scaled_or_mirrored_node_scales_the_errors_and_keeps_the_winding() {
        // How many of the cheapest level's triangles face the way their
        // corners' normals do (outward): mirroring must not turn any.
        let facing = |loaded: &Loaded| {
            let cheapest = loaded.levels.last().unwrap();
            let p = &loaded.data.positions;
            cheapest
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|t| {
                    let n = (p[t[1] as usize] - p[t[0] as usize]).cross(p[t[2] as usize] - p[t[0] as usize]);
                    let along: Vec3 = t.iter().map(|&i| loaded.data.normals[i as usize]).sum();
                    n.dot(along) > 0.0
                })
                .count()
        };
        let plain = load_ball(&cooked_ball(|_| {})).unwrap();
        let outward = facing(&plain);
        let triangles = plain.levels.last().unwrap().indices.len() / 3;
        assert!(outward * 100 >= triangles * 95, "{outward} of {triangles}");
        for scale in [[2.0, 2.0, 2.0], [-2.0, 1.0, 1.0]] {
            let loaded = load_ball(&cooked_ball(|json| {
                json["nodes"][0]["scale"] = serde_json::json!(scale)
            }))
            .unwrap();
            for (level, before) in loaded.levels.iter().zip(&plain.levels) {
                assert!(
                    (level.error - 2.0 * before.error).abs() < 1e-5,
                    "{scale:?}: {} vs {}",
                    level.error,
                    before.error
                );
            }
            assert_eq!(facing(&loaded), outward, "{scale:?}");
        }
    }

    #[test]
    fn broken_levels_are_errors_naming_the_extension() {
        type Edit = fn(&mut serde_json::Value);
        let edits: [(&str, Edit); 4] = [
            ("names an accessor", |j| {
                j["meshes"][0]["primitives"][0]["extensions"]["PONKO_lod"]["indices"][0] = 999.into()
            }),
            ("isn't a number of 0 or more", |j| {
                j["meshes"][0]["primitives"][0]["extensions"]["PONKO_lod"]["errors"][1] = (-1.0).into()
            }),
            ("different number", |j| {
                j["meshes"][0]["primitives"][0]["extensions"]["PONKO_lod"]["errors"] = serde_json::json!([0.1]);
            }),
            // Accessor 0 holds positions (VEC3), not indices.
            ("can't be read", |j| {
                j["meshes"][0]["primitives"][0]["extensions"]["PONKO_lod"]["indices"][0] = 0.into()
            }),
        ];
        for (needle, edit) in edits {
            let err = load_ball(&cooked_ball(edit))
                .err()
                .unwrap_or_else(|| panic!("{needle}: loaded"));
            assert!(err.contains("PONKO_lod") && err.contains(needle), "{needle}: {err}");
        }
    }
}
