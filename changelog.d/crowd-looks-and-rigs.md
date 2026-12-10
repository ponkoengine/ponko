<!-- area: Rendering -->
### Added
- Crowd characters have a custom value: `CrowdInstance::custom` (`with_custom`),
  a `Vec4` a crowd's material shader reads with `ponko_instance_custom()`
  (zero unless set; zero on the CPU path that WebGL2 takes).
- `Graphics::set_crowd_colors(crowd, first, colors)` and
  `set_crowd_custom(crowd, first, values)` change a run of characters' tints
  and custom values in place, 32 bytes a character, without replacing the
  list: their clips, times and places stay as they are. `crowd_custom` reads
  one back.
- `MeshData::append_on_joint(part, transform, joint)` adds a part skinned
  wholly to one joint, for skeletons and skinned meshes built in code
  (normals turned with the part; a mirroring transform keeps triangles
  facing out).
- The `crowd_animals` example: five kinds of animals in crowds, four-legged
  grazers and flapping birds, every skeleton, mesh and looping clip made in
  code, with a tint and a custom trim colour each.

### Changed
- `update_crowd` uploads 128 bytes a character (was 96): the tint and custom
  value travel next to the record. Each tint is turned linear once, and not
  again for a character with the same tint as the one before it.
