<!-- area: Rendering -->
### Added
- Frame generation: `Graphics::set_frame_generation` shows a generated frame
  between each two drawn ones, made from both, their depth and motion, with
  the UI laid over it unchanged; presented with vsync on consecutive
  refreshes. Back end: MetalFX frame interpolation on macOS 26 or later
  (`GpuFeature::FrameGeneration`); elsewhere every shown frame is drawn.
  `Graphics::frame_generation_stats` (`FrameGenerationStats`) counts drawn
  and shown frames, and `Graphics::save_generated_frame` saves a generated
  frame.
