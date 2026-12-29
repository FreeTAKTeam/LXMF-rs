# Fabric v0.22.0

This release contains the changes merged since v0.21.0. The daemon, SDK and
public package manifests are aligned at `0.22.0`, and all 22 public packages are
on crates.io at `0.22.0`.

The macOS archives are built by a separate workflow and are attached to this
release after the other assets. Their checksums are in `SHA256SUMS-macos.txt`.

It is a small release with two fixes for messages that `reticulumd` did not
deliver. One of them changes a default: a propagation node no longer asks for
proof of work unless its operator configures it. Read "Upgrade notes" if you
run a propagation node.

## Summary

- A message that was refused because the recipient's connection had just dropped
  is sent again on the next Link. Before, it could stay stuck.
- A daemon that uses its own propagation node no longer refuses its own
  messages with `invalid propagation stamp`.
- **Changed default:** the stamp cost of a `reticulumd` propagation node is 0
  instead of 22.5, and a configured cost below 13 is used as it is.

## Delivery

### A refused message goes out on the next Link (#895)

A Link still looks active for a while after the connection under it is lost.
When `reticulumd` sent a message in that time, the interface refused the packet
and nothing left the node, but the message was marked as sending. It then waited
for a proof that could not arrive, also after the recipient had reconnected,
while newer messages went through.

A refused packet still closes the Link, but the message stays outbound and goes
out on the next one. This covers direct and propagated delivery. Python LXMF has
the same stall, so this is a deliberate difference.

## Propagation

### A daemon knows the cost of its own node (#896)

A daemon never receives its own announce, so it did not know the stamp cost of
its own propagation node. It made stamps for the default cost of 16, and since
v0.20.0 its own node refused anything below 19.5. Most messages sent that way
failed. A hub on v0.21.0 refused 445 messages in one day.

The daemon now reads that cost from its own configuration.
`get_outbound_propagation_cost` reports it with the new `source` value
`local_node`.

### No proof of work by default (#896)

`[propagation_node] stamp_cost` defaults to 0. A configured cost is used as it
is, and zero is announced and reported as 0. This differs from LXMF 1.3.2, whose
default is 22.5 and minimum 13, and it takes back that part of v0.20.0 for
`reticulumd`. The `lxmd` command keeps its minimum of 13.

## Upgrade notes

Back up configuration, identities, databases and consumer state before
upgrading. No Rust API, configuration key or wire format changes in this
release.

**If you run a propagation node**

- Without `stamp_cost` in `[propagation_node]`, any sender can now store messages
  on the node without proof of work. The storage and entry limits still apply.
  Set `stamp_cost = 22.5` to keep the cost of v0.21.0.
- A `stamp_cost` below 13 was raised to 13. It now counts as written, so check
  the value.
- Other nodes set their own cost. Messages stamped at zero stay on this node
  unless the other node also accepts zero.

**Everyone**

- Restart the daemon as part of the upgrade. A message that is stuck in a running
  daemon goes back into the queue at the restart.

## Known limitations

- The daemon still needs a while to notice a lost connection (#895).
- The limitations listed in the
  [v0.21.0 notes](release-notes-v0.21.0.md#known-limitations) still apply.

## Qualification and remaining work

The canonical release reference remains Python Reticulum 1.5.2 with Python LXMF
0.9.6. This release does not claim full parity with RNS 1.6.2 or LXMF 1.3.2.

Compatibility with stamp-enforcing Python peers is not claimed for v0.22.0
until *Fabric release qualification* has run on its published archive. The
report will be linked here.

Both fixes have automated tests. They were not tested on a real hub with a real
phone before this release. Real networks, physical radios, production memory
stability and long-duration field acceptance are not established here.
