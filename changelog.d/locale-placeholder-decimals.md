### Fixed
- A translation placeholder that asks for more decimals than Rust formats
  (`{n:70000}`, more than 65 535) no longer panics when the string is
  formatted: a placeholder shows at most 20 decimals, and one asking for
  more gets 20. A string table is data (a mod's or a download's language
  file), so the panic was reachable from one.
