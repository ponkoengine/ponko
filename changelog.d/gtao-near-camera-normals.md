### Fixed

- Ambient occlusion no longer darkens open ground near the camera. The normal it rebuilds from the depth fell back to facing the camera wherever neighbouring pixels lie less than about 1 cm apart (the cross product of the two steps was under the floor meant for degenerate steps), so at high resolutions every surface within some metres of the camera read as occluded. Its positions are now also relative to the camera, so a scene thousands of metres from the origin keeps the precision those short steps need.
