<!-- area: Networking -->
### Added
- Server-ordered sessions (`Lockstep::serve`) take inputs larger than a packet,
  up to `ServeOptions::max_input_bytes` (64 KiB by default, at most
  `MAX_SERVED_INPUT_BYTES`, 128 KiB), for large atomic commands. An input
  over 1024 bytes travels in parts and the server orders it only once it
  has all of it; a tick larger than a packet reaches every client in parts
  and runs whole. Lost, reordered and repeated parts are handled, and joins,
  rejoins and desync checks work while large commands are in flight. Small
  inputs keep their packets and delay.
- `Lockstep::input_limit` and `Lockstep::try_set_input_bytes` (also on `ctx.net`):
  the limit in use, and setting an input with an error instead of a panic
  when it is too large (`InvalidInput`) or would wait behind the player's
  earlier large commands (`WouldBlock`).
- `DropReason::InputTooLarge` and `DropReason::TickHistoryLimit`: the
  server drops a client that announces an input over its limit, or falls
  more than 16 MiB of large ticks behind.

### Changed
- The lockstep wire version is 4: the server-ordered `WELCOME` carries the
  input limit and a connection number, and `ORDER_PART`, `TICK_PART` and
  `PART_ACK` packets carry large inputs and ticks. Sessions are not
  compatible with earlier builds.
- In a server-ordered session an input set while the player's queue of
  inputs waiting for the server is full waits for a later tick instead of
  going out with the next one.
