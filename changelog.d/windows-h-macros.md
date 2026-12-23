<!-- area: C and C++ -->
### Breaking changes
- `near` and `far` of `PonkoCamera3D` and `PonkoViewModel` are `near_plane` and `far_plane` now.
  `windows.h` defines `near` and `far` as empty macros. In a C program that
  included it first the two fields vanished and the struct was 8 bytes too
  small for the library; in C++, setting them didn't compile.
  The layout is the same.
  Instead: write `near_plane` and `far_plane`.
  Before:
  ```c
  PonkoCamera3DEx camera = {.struct_size = sizeof camera, .version = PONKO_CAMERA3D_EX_VERSION};
  ponko_ctx_camera3d_ex(ctx, &camera);
  camera.camera.near = 0.05f;
  ```
  After:
  ```c
  PonkoCamera3DEx camera = {.struct_size = sizeof camera, .version = PONKO_CAMERA3D_EX_VERSION};
  ponko_ctx_camera3d_ex(ctx, &camera);
  camera.camera.near_plane = 0.05f;
  ```

### Fixed
- `ponko.hpp` compiles after `windows.h` without `NOMINMAX`: its calls to
  `std::min` and `std::max` no longer meet the macros of the same name.
