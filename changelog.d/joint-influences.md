### Fixed
- A skinned glTF mesh with more than four joints per corner keeps the four
  strongest of all its sets, scaled to add up to 1. It kept the first set,
  whatever the others held.
