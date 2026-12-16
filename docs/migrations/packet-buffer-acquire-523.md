# Correctly spelled buffer acquisition API (#523)

`reticulum-rs-transport` 0.17.1 and `reticulum-rs-core` 0.17.1 add
`acquire_buf(len)` and `acquire_buf_max()` to:

- `rns_transport::packet::PacketDataBuffer`
- `rns_transport::buffer::StaticBuffer<N>`
- `rns_core::buffer::StaticBuffer<N>` (and therefore its `PacketDataBuffer` alias)

The misspelled `accuire_buf` / `accuire_buf_max` stay as `#[deprecated]`
forwarding aliases with identical behavior, so existing callers keep compiling
and only see a deprecation warning.

## Migration

Rename the calls; no other change is needed:

```rust
link.decrypt(packet.data.as_slice(), buffer.acquire_buf_max())?;
buffer.read(packet.data.acquire_buf(remaining))?;
```

All in-repository callers were migrated in the same change.

## Behavior and bounds (unchanged)

- `PacketDataBuffer::acquire_buf(len)` resizes to `min(len, PACKET_DATA_MAX)`;
  `acquire_buf_max()` resizes to `PACKET_DATA_MAX`.
- `StaticBuffer<N>::acquire_buf(len)` sets the length to `len` and panics if
  `len > N`; `acquire_buf_max()` sets it to `N`.

## Removal

The aliases will be removed in the next release that is allowed to break the
public Rust API of these crates (the next minor version bump), with a note in
that release's notes. Regressions in `rns-transport/src/packet_tests.rs`
cover old/new parity and length bounds until then.
