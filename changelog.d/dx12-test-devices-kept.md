### Fixed
- GPU tests on Direct3D 12: a test that opens one device per case no longer
  keeps every earlier device (and its memory) alive until it ends. A test
  with 36 renderers ran a 4 GB card out of memory, the device was removed,
  and every later GPU test in the process found no adapter.
