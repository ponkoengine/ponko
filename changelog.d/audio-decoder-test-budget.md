### Fixed
- The empty WebM soundtrack regression limits decoder packet reads, so
  system load cannot make a finite decode look like a loop.
