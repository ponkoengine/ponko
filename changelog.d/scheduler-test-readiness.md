### Fixed
- Scheduler and background-job tests synchronize on worker progress, so
  scheduling delays do not decide whether the tests exercise concurrency.
