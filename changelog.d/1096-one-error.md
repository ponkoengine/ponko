<!-- area: API and crate layout -->
### Added
- `?` turns `std::io::Error`, `String`, `&str`, `AnimationGraphError`, `ScenarioError` and `OrderError` into `ponko::Error`, so startup code in `Game::try_setup` needs no conversions.
- `ErrorKind::Network` (C: `PONKO_ERROR_NETWORK`) for connections that fail. A port in use, an address of another machine and a port that needs administrator rights each say what to do.

### Changed
- C and C++: a failed networking call has the kind of the failure (`PONKO_ERROR_NETWORK`, `_INVALID`, `_LIMIT`) instead of `PONKO_ERROR_IO` or `_INVALID` for all of them. Its status is the same as before.

### Breaking changes
- Networking calls return `ponko::Error` instead of `std::io::Error`: `Net`, `NetMessages`, `LobbyClient`, `SteamClient`, `SteamLobby` and `Networking::message_error`.
  `InvalidInput` is now `ErrorKind::Invalid`, `WouldBlock` (a full queue) `ErrorKind::Limit`, and `NotConnected` and the other connection errors `ErrorKind::Network`.
  Instead: return `Result<_, Error>` and match on `ErrorKind`.
  Before:
  ```rust
  fn host() -> std::io::Result<NetMessages> {
      let mut net = NetMessages::host("0.0.0.0:7777", 8)?;
      match net.send_to_all(Lane::Reliable, b"hello") {
          Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
          other => other?,
      }
      Ok(net)
  }
  ```
  After:
  ```rust
  # use ponko::net::{Lane, NetMessages};
  fn host() -> Result<NetMessages, Error> {
      let mut net = NetMessages::host("0.0.0.0:7777", 8)?;
      match net.send_to_all(Lane::Reliable, b"hello") {
          Err(e) if e.kind() == ErrorKind::Limit => {}
          other => other?,
      }
      Ok(net)
  }
  ```
- `AssetSource::read` returns `Result<Vec<u8>, Error>`.
  Instead: change the signature; `std::fs::read(path)?` converts by itself, and a missing file is an error of kind `ErrorKind::NotFound`.
  Before:
  ```rust
  fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
      self.files.get(name).cloned().ok_or_else(|| std::io::ErrorKind::NotFound.into())
  }
  ```
  After:
  ```rust
  # use std::collections::HashMap;
  # struct Source { files: HashMap<String, Vec<u8>> }
  # impl ponko::assets::AssetSource for Source {
  # fn id(&self) -> &str { "files" }
  fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
      self.files.get(name).cloned().ok_or_else(|| Error::new(ErrorKind::NotFound, format!("no {name}")))
  }
  # }
  ```
- `JoinState::restore`, `SaveSection::restore` and the closures of `Migration` (`convert_component`, `convert_field`, `convert_resource`, `entities`, `save`) fail with `Error` instead of `String`.
  Instead: change the signature of `restore`, and add `.into()` to a text error.
  Before:
  ```rust
  Migration::new().convert_field("Health", "max", |v| v.as_i64().map(|n| json!(n * 10)).ok_or("not a number".to_string()))
  ```
  After:
  ```rust
  # use ponko::reflect::Migration;
  # let _ =
  Migration::new().convert_field("Health", "max", |v| v.as_i64().map(|n| json!(n * 10)).ok_or("not a number".into()))
  # ;
  ```
- `NodeProperties::read`, `GpuTier::from_str`, `PerfReport::save` and `Graphics::save_pipeline_cache` fail with `Error`.
  Instead: read the text of the error with `message()`.
  Before:
  ```rust
  let why: String = "webgl".parse::<GpuTier>().unwrap_err();
  ```
  After:
  ```rust
  # use ponko::render::GpuTier;
  let why: String = "webgl".parse::<GpuTier>().unwrap_err().message().to_owned();
  # let _ = why;
  ```
