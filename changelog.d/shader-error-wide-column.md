### Fixed
- Showing a shader error past column 65 536 (`ShaderDiagnostic`'s `Display`,
  so the log, the MCP tool `shader_status` and the inspector) no longer
  panics: past column 201 the caret line names the column instead of padding
  out to it.
