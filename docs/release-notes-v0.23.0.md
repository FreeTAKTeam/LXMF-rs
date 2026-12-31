# Fabric v0.23.0

This release contains the changes merged since v0.22.0. The daemon, SDK and
public package manifests are aligned at `0.23.0`, and all 22 public packages are
on crates.io at `0.23.0`.

The macOS archives are built by a separate workflow and are attached to this
release after the other assets. Their checksums are in `SHA256SUMS-macos.txt`.

It is a small release with one fix, in the RPP engine `rpp-core`. `reticulumd`,
the SDK and the other crates only change their version number.

## Summary

- A download over RPP no longer fails because the phone's clock is a little
  ahead of the hub's. Up to 60 seconds are accepted.
- A refused download is reported as refused, not as "size or count limit
  exceeded".
- **Rust API:** `RppError` has a new variant, `Rejected`.

## RPP

### Requests from a clock that is ahead (#898, #899)

The publisher refused every request that was issued later than its own clock
said. A phone that was one second ahead could not download anything.

The publisher, and the inbox that answers Offers, now accept a request issued up
to 60 seconds ahead of their own clock (`MAX_CLOCK_SKEW_SECS`). When a request
expires does not change. An early request stays recorded until it expires, so a
copy of it only gets the first answer.

This is a deliberate difference from the RPP 0.3 RC1 profile, which asks for
`issued ≤ now`. The wire format does not change. See
[rpp-core](rpp/rpp-core.md).

### A refused request says so (#899)

The receiver reported the wire status REJECTED as `RppError::LimitExceeded`. It
now reports `RppError::Rejected`, with a hint to check both clocks. REJECTED
carries no reason, so the receiver cannot say for certain that a clock is the
cause. The publisher logs the times of a request that it refused as expired.

## Upgrade notes

Back up configuration, identities, databases and consumer state before
upgrading. No configuration key or wire format changes in this release.

- **Hubs:** upgrading the publishing side is enough. Existing phone apps can then
  download with a clock that is up to 60 seconds ahead.
- **Apps:** the clearer error needs a build on this version.
- **Rust code that uses `rpp-core`:** `RppError` is not `#[non_exhaustive]`, so a
  `match` that lists every variant needs an arm for `Rejected`. Code that treated
  `LimitExceeded` as a refusal by the publisher must check for `Rejected`.
  `rpp-core` is not published on crates.io; use the release tag.

## Known limitations

- If a publisher restarts within the 60 seconds, an early request that it
  already served can run once more, because the record of it is lost. Fixed after
  this release for publishers that keep their replay records on disk
  ([#914](https://github.com/FreeTAKTeam/LXMF-rs/issues/914), see the
  [restart contract](rpp/rpp-core.md#restart-contract); the restart tests pass in
  [CI](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/52835341589)).
  Applications must turn this on: by default the records stay in memory.
- A phone whose clock is behind is still refused right after a publisher
  restarts, for as many seconds as the clock is behind. RC1 asks for this check.
- The limitations listed in the
  [v0.22.0 notes](release-notes-v0.22.0.md#known-limitations) still apply.

## Qualification and remaining work

The canonical release reference remains Python Reticulum 1.5.2 with Python LXMF
0.9.6. This release does not claim full parity with RNS 1.6.2 or LXMF 1.3.2.

Compatibility with stamp-enforcing Python peers: the *Fabric release
qualification* run on the published archive `fabric_0.23.0_linux-x86_64.tar.gz`
(SHA-256 `a461495b182a6198d5af7a45ff36c852a61a20aadfc15c7fa68ff5e495b56844`)
gave the verdict **qualified**. All 12 daemon scenarios passed against Python
RNS 1.6.2 and LXMF 1.3.2 with `enforce_stamps = yes`. The report is the release
asset
[`fabric-release-qualification.md`](https://github.com/FreeTAKTeam/LXMF-rs/releases/download/v0.23.0/fabric-release-qualification.md)
([run](https://github.com/FreeTAKTeam/LXMF-rs/actions/runs/52575845778)). It
covers the Linux x86-64 archive only, and it does not run the Rust tools or the
embedded crates.

The fix has automated tests. It was not tested with a real phone and hub before
this release. Real networks, physical radios, production memory stability and
long-duration field acceptance are not established here.
