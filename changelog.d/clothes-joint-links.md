### Fixed
- Clothes and other parts from another model file (`SkinOf`) no longer look up
  their joints by name for every draw and frame. The joints are found once for
  each pair of skeletons and kept while both are in use, so such a part costs
  the same as one made with the character's own skeleton. Animation clips on
  another skeleton forget skeletons that are gone, and their name table no
  longer keeps two animators from sampling one clip at the same time.
