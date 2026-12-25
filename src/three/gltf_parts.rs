//! Colliders of several shapes in a glTF scene: which nodes are the parts
//! of a `ponko:collider` = `children` node, and the one shape they make.

use super::gltf_props::{NodeBody, NodeCollider, NodeProperties};

/// A node whose shape is a part of another node's collider. It is only
/// that: it has no entity, model or body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Part {
    /// The node with `ponko:collider` = `children`.
    pub owner: usize,
    /// The shape it adds.
    pub shape: NodeCollider,
}

/// What [`find`] reads of a node.
pub(super) struct PartNode<'a> {
    pub parent: Option<usize>,
    pub name: &'a str,
    pub has_mesh: bool,
    pub props: &'a NodeProperties,
}

/// The shape a node's name asks for, as other tools name collision shapes:
/// `UCX_`, `UBX_`, `USP_` and `UCP_` in front (hull, box, sphere, capsule),
/// `-convcolonly` (hull) and `-colonly` (triangles; a hull for a `moving`
/// body, which triangles can't be) behind. The number Blender puts after
/// a name used twice (`.001`) doesn't count.
pub(super) fn named_shape(name: &str, moving: bool) -> Option<NodeCollider> {
    let name = match name.rsplit_once('.') {
        Some((stem, digits)) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => stem,
        _ => name,
    };
    let fronts = [
        ("UCX_", NodeCollider::Hull),
        ("UBX_", NodeCollider::Box),
        ("USP_", NodeCollider::Sphere),
        ("UCP_", NodeCollider::Capsule),
    ];
    if let Some((_, shape)) = fronts.iter().find(|(front, _)| name.starts_with(front)) {
        return Some(*shape);
    }
    if name.ends_with("-convcolonly") {
        Some(NodeCollider::Hull)
    } else if name.ends_with("-colonly") {
        Some(if moving {
            NodeCollider::Hull
        } else {
            NodeCollider::Trimesh
        })
    } else {
        None
    }
}

/// For each of `nodes` (parents before their children) the collider it is
/// a part of: every node with a shape under a `children` node, down to
/// the next node with a body of its own or a prefab in its place. On a
/// mistake, the node it is in and what to do about it.
pub(super) fn find(nodes: &[PartNode]) -> Result<Vec<Option<Part>>, (usize, String)> {
    let mut parts: Vec<Option<Part>> = vec![None; nodes.len()];
    // The `children` node each node's own children are under.
    let mut under: Vec<Option<usize>> = Vec::with_capacity(nodes.len());
    for (i, node) in nodes.iter().enumerate() {
        let props = node.props;
        let above = node.parent.and_then(|p| under[p]);
        let apart = props.body.is_some() || props.prefab.is_some();
        let is_owner = props.collider == Some(NodeCollider::Children) && props.prefab.is_none();
        let owner = match above {
            Some(owner) if !apart => owner,
            _ => {
                under.push(is_owner.then_some(i));
                continue;
            }
        };
        under.push(Some(owner));
        let whole = nodes[owner].name;
        if is_owner {
            let message = format!(
                "its \"ponko:collider\" is \"children\", and so is that of \"{whole}\" above it: take it off here, or give the node a \"ponko:body\" of its own"
            );
            return Err((i, message));
        }
        let moving = nodes[owner].props.body == Some(NodeBody::Dynamic);
        let named = || named_shape(node.name, moving).filter(|_| node.has_mesh);
        let Some(shape) = props.collider.or_else(named) else {
            continue;
        };
        let only_shape = NodeProperties {
            collider: props.collider,
            hidden: props.hidden,
            ..NodeProperties::default()
        };
        if *props != only_shape {
            let message = format!(
                "it is a part of the collider of \"{whole}\" and takes only \"ponko:collider\": put its other ponko: properties on \"{whole}\""
            );
            return Err((i, message));
        }
        if moving && shape == NodeCollider::Trimesh {
            let message = format!(
                "it is a part of \"{whole}\", which moves, and triangles have no inside to move with: use \"hull\", or several boxes"
            );
            return Err((i, message));
        }
        parts[i] = Some(Part { owner, shape });
    }
    for (i, node) in nodes.iter().enumerate() {
        let is_owner = node.props.collider == Some(NodeCollider::Children) && node.props.prefab.is_none();
        if is_owner && !parts.iter().flatten().any(|p| p.owner == i) {
            let message = "its \"ponko:collider\" is \"children\", but no object under it has a shape: give one a \"ponko:collider\" (box, sphere, capsule, hull) or a name like \"UCX_Leg\"";
            return Err((i, message.into()));
        }
    }
    Ok(parts)
}

/// What the triangles of a mesh with these `parts` (ranges of its corners,
/// each with its material) are made of: the names of the materials.
#[cfg(feature = "physics3d")]
pub(super) fn surfaces(
    parts: &[(std::ops::Range<u32>, usize)],
    materials: &[crate::collision::SurfaceId],
) -> crate::d3::Surfaces {
    crate::d3::Surfaces::triangles(parts.iter().map(|(corners, material)| {
        let name = materials.get(*material).copied().unwrap_or_default();
        (corners.start / 3, name)
    }))
}

/// A mesh that is a part of a collider.
#[cfg(feature = "physics3d")]
pub(super) struct Shape<'a> {
    pub kind: NodeCollider,
    /// Where it is in the collider's space, its scale included, which may
    /// mirror it.
    pub at: super::Transform3D,
    pub mesh: &'a super::MeshData,
    /// The slant in `mesh`, taken out again: `at` is where the node is
    /// under the collider's, whose own scale isn't in it.
    pub skew: glam::Mat4,
    pub surfaces: crate::d3::Surfaces,
}

/// The one shape of `parts`, each fitted to its mesh. An error names the part
/// by its number in `parts`.
#[cfg(feature = "physics3d")]
pub(super) fn join(parts: &[Shape]) -> Result<crate::d3::CollisionMeshData, (usize, &'static str)> {
    use crate::d3::CollisionMeshData;
    use glam::{Mat4, Quat, Vec3};
    let mut shapes = Vec::with_capacity(parts.len());
    for (
        k,
        Shape {
            kind,
            at,
            mesh,
            skew,
            surfaces,
        },
    ) in parts.iter().enumerate()
    {
        let upright = if *skew == Mat4::IDENTITY { *skew } else { skew.inverse() };
        let moved = |by: Mat4| -> Vec<Vec3> {
            let by = by * upright;
            mesh.positions.iter().map(|&p| by.transform_point3(p)).collect()
        };
        let shape = match kind {
            NodeCollider::Hull => CollisionMeshData::convex_hull(&moved(at.matrix()))
                .map(|hull| (Vec3::ZERO, Quat::IDENTITY, hull))
                .ok_or("its mesh has no volume for a convex hull"),
            NodeCollider::Trimesh => {
                let mut triangles: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
                if at.scale.element_product() < 0.0 {
                    // Mirrored: turned around, so they still face out.
                    triangles.iter_mut().for_each(|t| t.swap(1, 2));
                }
                CollisionMeshData::trimesh(&moved(at.matrix()), &triangles)
                    .map(|mesh| (Vec3::ZERO, Quat::IDENTITY, mesh.made_of(surfaces.clone())))
                    .ok_or("its mesh has no triangles to collide with")
            }
            // In the part's own frame, so a turned box stays a tight one.
            _ => super::gltf_scene::fit_primitive(*kind, &moved(Mat4::from_scale(at.scale)))
                .and_then(|c| {
                    let shape = CollisionMeshData::primitive(c.shape)?;
                    Some((at.position + at.rotation * c.offset, at.rotation, shape))
                })
                .ok_or("its mesh has no size to fit a shape to"),
        };
        shapes.push(shape.map_err(|message| (k, message))?);
    }
    CollisionMeshData::joined(&shapes).ok_or((0, "its mesh has corners that aren't finite numbers"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_other_tools_say_the_shape() {
        for (name, moving, shape) in [
            ("UCX_Table_01", true, Some(NodeCollider::Hull)),
            ("UBX_Table", true, Some(NodeCollider::Box)),
            ("USP_Table.001", true, Some(NodeCollider::Sphere)),
            ("UCP_Table", false, Some(NodeCollider::Capsule)),
            ("Leg-convcolonly", false, Some(NodeCollider::Hull)),
            ("Leg-colonly.002", false, Some(NodeCollider::Trimesh)),
            ("Leg-colonly", true, Some(NodeCollider::Hull)),
            ("Leg", true, None),
            ("Table_UCX_", true, None),
        ] {
            assert_eq!(named_shape(name, moving), shape, "{name}");
        }
    }
}
