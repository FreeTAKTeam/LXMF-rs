# Fabric v0.21.0

This release contains the changes merged since v0.20.0. The daemon, SDK and
public package manifests are aligned at `0.21.0`, and all 22 public packages are
on crates.io at `0.21.0`.

The macOS archives are built by a separate workflow and are attached to this
release after the other assets. Their checksums are in `SHA256SUMS-macos.txt`.

It is mostly a transport release: relays find destinations faster, a slow peer
no longer stops the node, and TCP hubs send their clients less traffic. It also
fixes a security problem on closed Links. Two library APIs change, so read
"Upgrade notes" before you upgrade code that uses them.

## Summary

- **Security:** a Link without a session no longer encrypts or accepts data
  with an all-zero key. Releases up to v0.20.0 are affected.
- A relay queues lookups that are over its announce budget instead of dropping
  them. 1,000 lookups through two relays finish in about 3 seconds.
- Destinations of a restarted node are reachable again in 1 to 3 seconds
  instead of about 34, when the relay next to it runs this release.
- Clients of a TCP server get each relayed announce once instead of twice.
- A peer that stops reading no longer blocks the whole node.
- Links prove plain data only when the receiver asks for it, as in Python.
- `rdo-core` gains one Identity per object, signed records, batch reads,
  durable owner state, withdrawal and relationship lookup.

## Security

### A Link with no session is refused (#885)

A Link has no session key before its handshake and after it closes. Fabric then
used an empty, all-zero key. When an owner finished an answer after the other
end had closed its Link, the answer was still sent, and anyone who saw the
packet could read it. In the other direction, a pending or closed Link accepted
packets made with that key.

`Link::encrypt` and `Link::decrypt` now return `RnsError::ConnectionError` when
there is no session, as Python raises. The answer is not sent and the caller
gets the error. Links in normal use were not affected. Upgrading is
recommended.

## Finding destinations through relays

### Lookups wait for the announce budget (#858, #867, #884)

A relay that could not send an unknown path request at once dropped it and then
ignored retries for 30 seconds. It also judged the request by the budget of the
interface it came from. Now:

- Each outgoing interface answers for its own budget.
- A lookup over budget waits in a queue for that interface, for up to 30
  seconds and up to 1,024 lookups per requesting interface. Requesting
  interfaces take turns, so a flood from one neighbour delays only its own
  lookups.
- An interface sends no more than before: lookups and announces still share
  `announce_cap`. Radio links keep their protection.
- A stamped 64-byte path request no longer counts as a protocol violation.

Measured on loopback TCP with two relays and default limits, 1,000 lookups
resolve in 2.7 to 4.0 seconds. Before, 16 to 205 of them resolved in a minute.

### Dead paths are dropped sooner (#858, #884)

A relay waited 600 seconds for the proof of a Link request, and kept the path
to a node that had restarted elsewhere for that long. It now waits 6 seconds
per remaining hop plus the time of one packet, as Python does.

### Link requests are held while a path is found again (#889, #890)

A relay that gets a Link request but has no live path holds it for up to 6
seconds, asks for a new path, and sends the request on when the path arrives.
It holds at most 1,024 requests. Python drops such a request, so this is a
deliberate difference.

### Known paths are answered on time (#887)

A relay answers a lookup for a path it knows 400 ms after it arrived, or 1.9
seconds for a roaming interface. These waits are Python's. Before, the answer
then also waited for a timer that ran once a second.

## Transport

- **Announces to TCP clients (#891).** Each client that a TCP server interface
  accepted got every relayed announce twice, about five seconds apart. It now
  gets it once. A client that connects after the first copy still gets the
  repeat. Outgoing TCP connections, radio, other interfaces and local
  shared-instance clients keep the repeat. This differs from Python and has no
  setting.
- **Slow peers (#861, #868).** When a peer stopped reading and its queue was
  full, every further packet for it held the transport locks for up to 200 ms.
  Packets for a full queue now wait behind it without those locks, and healthy
  subscribers of a fan-out are served first.
- **No-delay on plain TCP (#861, #866).** `tcp_client`, `tcp_server` and
  shared-instance `local` interfaces set `TCP_NODELAY` by default, as Python
  does. In the loopback Link benchmark an event and its echo take 0.39 ms
  instead of 87.9 ms.
- **Link proofs (#860, #872).** A Link proves plain data only when the receiving
  side asks for it, following the destination's `ProofStrategy`. Before, Fabric
  signed a proof for every packet. `reticulumd` asks for proofs on its LXMF
  destinations, so LXMF delivery receipts work as before.
- **Large Resources (#863, #875).** Later segments of a Resource are read,
  compressed and encrypted on a worker, without the transport or Link locks.
  Sending 50 MiB with compression, the p99 echo on another Link fell from about
  180 ms to 1.3 ms.
- **`rnsh` login (#886).** The listener could drop the client's version message
  on a busy machine, and the login failed with "version negotiation timed out".

## Reticulum Distributed Objects: `rdo-core`

`rdo-core` and `rpp-core` are not on crates.io. Use the release tag.

- **One Identity per object (#877).** Owner binding v2 of RDO Draft 0.4. A
  caller finds an object from its hash alone. Binding v1 stays available as the
  legacy binding.
- **Signed records and batch reads (#878).** A client fetches many objects over
  one Link and checks each signature itself, also from a node that only holds
  copies.
- **Durable owner state (#862, #880).** With the new `sqlite` feature, a new
  revision and the answered request are saved in one transaction before the
  answer leaves. A repeated request after a restart gets the same answer.
  Object private keys are not stored; keeping them is up to the application.
- **Roles, withdrawal and owner statements (#881).** Relationship ends can carry
  roles, an owner can end an object with a signed final revision, and a record
  can prove which Twin owns the object.
- **Relationship lookup (#882).** A client that has only an object's ID can ask
  a node which Relationships and Properties name it. Only records that were
  offered to that node are found.
- **Access per object (#862, #873).** `Policy` decides for each object. In
  `rpp-core`, a recipient of one Package could read the publication record of
  any other shared Package; it now checks the Package that was asked for.
- **Requests (#862, #874).** A lookup sends one path request instead of two, and
  owners accept requests up to 64 KiB, sent as a Resource.

## Tooling, CI and documentation

- **RDO network test (#883, #864, #876).** A graph test over separate node
  processes, with a runbook in `docs/runbooks/rdo-graph-network-test.md`, and a
  measurement of 1,000 lookups through two relays in
  `docs/performance/rdo-two-relay-lookup.md`.
- **Release pipeline (#857, #869, #870).** macOS is built by its own workflow, on
  Intel runners, so it cannot block a release.
- **CI (#879, #888).** Clippy from Rust 1.101 passes, and the interoperability
  check never gives two nodes the same port.

## Upgrade notes

Back up configuration, identities, databases and consumer state before
upgrading. No configuration file or wire format changes in this release.

**API changes**

- `reticulum-rs-transport`: a Link no longer proves plain data by default. A host
  that registers its own destination and needs proofs, including its own
  `lxmf.delivery` destination, must set `ProofStrategy::All`. For a Link opened
  from this side, call `Link::set_proof_strategy`.
- `reticulum-rs-transport`: `Link::encrypt` and `Link::decrypt` fail on a Link
  with no session.
- `reticulum-rs-transport`: the default Link proof timeout follows the distance.
  `set_link_proof_timeout_secs` still fixes it.
- `rdo-core`: `Policy::may_read` and `Policy::may_propose` take the object as an
  extra parameter. `Revision::body` is optional. `OwnerService::owners()` is
  replaced by `owner(&object)`.

**Behaviour**

- A packet that waits behind a full queue counts as sent. If it then expires,
  the sender learns it from the missing proof. Link, Channel, request and
  Resource sends still report the failure directly in most cases.
- A TCP client whose queue was full when an announce was sent does not get a
  second copy. It waits for the next announce or requests a path.

## Known limitations

- A stock Python relay on the way still drops lookups over its own budget, and
  still checks its answers once a second.
- While the connection to a node that died still looks open, as on radio or
  after a power cut, finding it again still takes about 30 seconds.
- A subscriber that keeps reading, only slowly, still slows its publisher
  (#861).
- The receiving side of a Resource still decompresses and writes under the
  transport lock (#863).
- `reticulumd` still panics at start when its RPC Unix socket path is too long
  (#842).

## Qualification and remaining work

The canonical release reference remains Python Reticulum 1.5.2 with Python LXMF
0.9.6. This release does not claim full parity with RNS 1.6.2 or LXMF 1.3.2.

Compatibility with stamp-enforcing Python peers: the *Fabric release
qualification* run on the published archive `fabric_0.21.0_linux-x86_64.tar.gz`
(SHA-256 `27797f98f018b6a371f37afea70acb6f9aaa0e8c46153e1fcbe08b04493d99b2`)
gave the verdict **qualified**. All 12 daemon scenarios passed against Python
RNS 1.6.2 and LXMF 1.3.2 with `enforce_stamps = yes`. The report is the release
asset
[`fabric-release-qualification.md`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.21.0/fabric-release-qualification.md)
([run](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/52020554376)). It
covers the Linux x86-64 archive only, and it does not run the Rust tools or the
embedded crates.

The measurements above were taken on one machine over loopback. Real networks,
physical radios, production memory stability and long-duration field acceptance
are not established here.
