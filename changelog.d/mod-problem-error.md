### Added
- `ModProblem` implements `std::error::Error`, so the problem of a refused
  mod (`ModError::problem`) can be returned as a `Box<dyn Error>` or given to
  a logging library on its own.
