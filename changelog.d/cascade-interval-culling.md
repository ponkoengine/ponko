<!-- area: Rendering -->
### Changed
- Sun cascades after the first draw only the casters whose shadow can
  reach a point they shade: points nearer than where an earlier cascade's
  box holds the whole view take their shadow from that one, so a caster
  whose swept shadow stays there is left out of the later maps.
