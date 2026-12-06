// A sheet of cover that lies on the terrain: puddles, wet sand, snow drifts.
// Give it a flat mesh with a vertex a metre or less apart (MeshData::heightfield
// of zeros), a transparent material, and read the ground from the terrain
// height map (Graphics::create_terrain_height_map).
//
// material.custom[0]: x how far above the ground it floats (a few
// centimetres, so it doesn't z-fight), y the height of the water line, z how
// far above that line the layer fades out over.

fn vertex(v: Vertex) -> Vertex {
    var out = v;
    out.position.y = ponko_terrain_height(v.position.xz) + material.custom[0].x;
    out.normal = ponko_terrain_normal(v.position.xz);
    return out;
}

fn surface(s: Surface) -> Surface {
    var out = s;
    // Fully there where the ground is below the water line, gone `z` above it.
    let depth = material.custom[0].y - ponko_terrain_height(s.world.xz);
    out.alpha = s.alpha * clamp(depth / max(material.custom[0].z, 0.001), 0.0, 1.0);
    return out;
}
