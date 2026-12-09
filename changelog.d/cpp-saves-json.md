### Added

- C and C++ save and load a reflected resource as JSON, the native form of `Storage::write_json` and `read_json`: `ponko_resource_json` and `ponko_resource_set_json` (C), `world_view::resource_json<T>`, `set_resource_json<T>`, `ctx::storage_write_json<T>` and `ctx::storage_read_json<T>` (C++). A damaged file fails with `PONKO_ERROR_JSON` and leaves the resource unchanged.
