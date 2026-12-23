### Fixed
- A glTF animation channel with bad key times no longer stops the whole file
  from loading. Of several keys at the same time the last one stays, and a
  channel whose times go back or are negative is left out; a warning names the
  file, the animation and the node.
