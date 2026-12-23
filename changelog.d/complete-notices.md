<!-- area: Development and releases -->
### Fixed
- `THIRD-PARTY-NOTICES.txt` (`ponko package`, `ponko notices`) is complete:
  - it has the license of the Hack font, and any license text beside a font of
    the same name;
  - Rust's standard library is listed, with the libraries it is made of on the
    package's platform and their licenses;
  - a library whose published source has no license file (egui, kira and taffy
    among them) comes with the standard text of its license and its authors,
    not a link. The command names a library whose text is still missing.
