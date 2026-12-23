<!-- area: Assets, scenes and saves -->
### Fixed
- Infinity and NaN in a reflected component or resource survive a save and a
  load, in both save formats, in scenes and prefabs, and for C components. They
  were written as `null`, and the load then refused the whole file. They are
  saved as `{ "$float": "inf" }`, `"-inf"` or `"nan"`.
