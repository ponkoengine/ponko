### Fixed

- Editor: Save and Save as while the game was playing wrote the world the game had changed (moved entities, collected pickups) into the scene file, and after Stop the editor said the scene was saved although the file no longer matched it. Saving now waits for Stop, or Keep to save what playing made.
