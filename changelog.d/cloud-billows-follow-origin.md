### Fixed
- The sky kit's volumetric cloud billows stay where they were in the sky
  across a world origin shift (`ponko::origin::shift`, #738). Before, the
  weather stayed put but the billows jumped by 0.3 times the shift. Drawn
  camera-relative, they also jumped by 0.3 times each move of the render
  origin.
