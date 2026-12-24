#!/usr/bin/env python3
"""list-assets.py <assets folder>: writes its index.json, the files the engine
fetches before setup. Names with accents are renamed to their composed form
(NFC), as `ponko package` writes them: macOS programs often leave `é` as an
`e` and a mark, which a web server takes for another name.
"""

import json
import os
import sys
import unicodedata

root = sys.argv[1]
names = []
for folder, folders, files in os.walk(root, topdown=False):
    for name in files + folders:
        composed = unicodedata.normalize("NFC", name)
        if composed != name:
            os.rename(os.path.join(folder, name), os.path.join(folder, composed))
for folder, _, files in os.walk(root):
    inside = os.path.relpath(folder, root).replace(os.sep, "/")
    prefix = "" if inside == "." else inside + "/"
    names += [prefix + f for f in files if not f.startswith(".") and prefix + f != "index.json"]
with open(os.path.join(root, "index.json"), "w") as out:
    json.dump(sorted(names), out)
