### Changed
- A scene or prefab whose JSON doesn't parse shows the line with a caret
  under the column after serde_json's "trailing comma at line 5 column 1",
  and a hint on what JSON allows (names in double quotes, no trailing
  comma, no comments) or, for a file cut short, that a bracket is left
  open. The editor's prefab outline now names the file too.
