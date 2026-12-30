# RDO lookup by hash through two relays

1,000 RDO objects, each with its own key pair and Destination and never
announced, are resolved by hash alone with `rdo_core::rns::resolve_object`:
client, relay, relay, owner. This answers part A of
[#864](https://github.com/FreeTAKTeam/LXMF-rs/issues/864).

Measured on 24 December 2026 on a 4-core cloud VM (Xeon 2.1 GHz). The tables
come from a `full` run while other builds ran on the machine. The one-minute
selection was then repeated on the idle machine: every case with the limits
opened and the memory figures agreed within a few percent. With the default
limits, private mesh and 64 lookups in parallel, 6 of 1,000 were resolved in the
first 5 seconds, so the misses are not an effect of the load.

## With #884: met with the default limits

[#884](https://github.com/FreeTAKTeam/LXMF-rs/pull/884) makes relays queue a
lookup that is over the announce budget instead of dropping it. Private mesh and
default stamps then resolve 1,000 of 1,000 in every case, with `reticulumd`'s
default limits, and no relay drops one:

| Stamps | RTT | In parallel | Resolved | p50 / p95 / p99 / max, ms | Retried | Total s |
|---|---|---:|---:|---|---:|---:|
| off | 0 | 1 | 1,000 | 3.3 / 4.5 / 4.7 / 6.7 | 0 | 3.28 |
| off | 0 | 16 | 1,000 | 43 / 44 / 44 / 45 | 0 | 2.68 |
| off | 0 | 64 | 1,000 | 171 / 173 / 173 / 174 | 0 | 2.68 |
| off | 0 | 256 | 1,000 | 670 / 671 / 672 / 2682 | 6 | 2.68 |
| off | 50 | 1 | 1,000 | 55 / 55 / 56 / 59 | 0 | 54.82 |
| off | 50 | 16 | 1,000 | 55 / 58 / 72 / 98 | 0 | 3.52 |
| off | 50 | 64 | 1,000 | 171 / 174 / 200 / 226 | 0 | 2.74 |
| off | 50 | 256 | 1,000 | 686 / 688 / 715 / 742 | 0 | 2.74 |
| default | 0 | 1 | 1,000 | 5.5 / 17 / 25 / 56 | 0 | 7.56 |
| default | 0 | 16 | 1,000 | 82 / 126 / 152 / 186 | 0 | 5.12 |
| default | 0 | 64 | 1,000 | 322 / 432 / 554 / 566 | 0 | 5.11 |
| default | 0 | 256 | 1,000 | 1280 / 2282 / 2502 / 2547 | 97 | 5.01 |
| default | 50 | 1 | 1,000 | 58 / 69 / 77 / 92 | 0 | 59.53 |
| default | 50 | 16 | 1,000 | 81 / 116 / 135 / 165 | 0 | 5.32 |
| default | 50 | 64 | 1,000 | 303 / 437 / 560 / 600 | 0 | 4.89 |
| default | 50 | 256 | 1,000 | 1242 / 2226 / 2426 / 2471 | 99 | 4.93 |

- Resolve, Link and READ of 1,000 at 50 ms, 64 at a time: 2.8 seconds, target 10.
- The 2% announce budget still holds and sets the pace: about 370 lookups a second
  at the 10 Mbit/s TCP guess. A slow interface passes few: 140 in 60 seconds with
  `bitrate = 62500`, and 3 with `bitrate = 1200`.
- Nobody needs to open the three limits below any more, apart from someone who
  wants the 1,000 in less than 3 seconds.
- A stock Python relay on the way still drops what is over its budget.

The machine was idle, and the case at 256 in parallel took 4 seconds with 44
retries in another run. Everything below was measured without #884.

## Result without #884

The target is 1,000 of 1,000 in both stamp profiles.

- **Private mesh, `reticulumd`'s TCP defaults: missed.** With no network delay,
  16 to 205 of 1,000 were resolved in 60 seconds. 64 at a time, all 1,000 took
  208 seconds in a separate run without that limit.
- **Default stamps, `always_stamp_lrs = false`: met, slowly.** 1,000 of 1,000 in
  seven of eight cases and 996 in the other. Some lookups took over 30 seconds.
- **With three existing settings opened on every node: met in every case.**
  Private mesh, 64 at a time: 0.2 seconds, or 0.9 at 50 ms round trip.
- **Resolve, Link and READ at 50 ms, 64 at a time, target 10 seconds:** 136 of
  1,000 with the defaults, 1,000 of 1,000 in 2.6 seconds with the settings
  opened.
- No case recorded a protocol violation at a relay.

## What stops the lookups

1. **A relay drops a lookup that is over its announce budget.** A relayed lookup
   spends the 2% `announce_cap` of the outgoing interface: 67 bytes at the
   10 Mbit/s TCP guess take 2.7 ms, so at most about 370 pass per second, or 250
   with a stamp (101 bytes). One that comes sooner is dropped, not queued.
   Lookups that start together therefore lose all but the first, wait 2 seconds
   and collide again. One at a time is no better: without delay the next lookup
   follows the last answer within a millisecond.
2. **A drop at the second relay costs 30 seconds.** The first relay has sent the
   lookup on, so it treats every repeat as a duplicate until its 30 second wait
   ends. In a run where only `relay-far` dropped lookups, it dropped eight and
   eight took 30 seconds. With that wait at 2 seconds (`relay_wait=2`), the
   longest default-stamp lookup fell from 32 to 8 seconds. `reticulumd` has no
   key for it.
3. **Above 3 lookups per second, a node queues only eight.** Past
   `ic_pr_burst_freq_new` (8 per second after two hours), lookups go to a queue
   of eight. When the relays let everything through, the owner's own queue
   overflows, and point 2 follows.

Stamps help only by accident: mining takes a few milliseconds and spaces the
lookups. So does delay when one lookup waits for the last.

Python RNS 1.6.2 has the same rules in `Transport.request_path` and
`path_request`: it drops over the cap, and holds repeats of a lookup in progress
for at least 15 seconds. That was read in its source, not measured.

## Default limits

| Stamps | RTT | In parallel | Resolved | p50 / p95 / p99 / max, ms | Retried | Total s | CPU s | Over budget, near / far |
|---|---|---:|---:|---|---:|---:|---:|---|
| off | 0 | 1 | 16 | 2002 / 30002 / 30002 / 30002 | 15 | cut at 60 | 0.1 | 31 / 1 |
| off | 0 | 16 | 102 | 2003 / 32004 / 46002 / 52003 | 98 | cut at 60 | 0.2 | 590 / 0 |
| off | 0 | 64 | 126 | 2003 / 46003 / 56003 / 58004 | 116 | cut at 60 | 0.3 | 1979 / 4 |
| off | 0 | 256 | 205 | 2002 / 46005 / 56006 / 58006 | 158 | cut at 60 | 0.6 | 7424 / 20 |
| off | 50 | 1 | 1,000 | 54 / 54 / 55 / 58 | 0 | 53.56 | 1.7 | 0 / 0 |
| off | 50 | 16 | 1,000 | 53 / 55 / 22056 / 30057 | 22 | 47.63 | 1.6 | 147 / 6 |
| off | 50 | 64 | 965 | 54 / 55 / 40056 / 58057 | 33 | cut at 60 | 1.6 | 1532 / 4 |
| off | 50 | 256 | 790 | 54 / 18055 / 50057 / 58059 | 52 | cut at 60 | 1.6 | 6982 / 18 |
| default | 0 | 1 | 1,000 | 8.3 / 24 / 2005 / 2020 | 15 | 39.69 | 9.8 | 239 / 0 |
| default | 0 | 16 | 1,000 | 12 / 2011 / 4014 / 8005 | 64 | 13.24 | 10.4 | 363 / 0 |
| default | 0 | 64 | 1,000 | 426 / 2405 / 4408 / 32039 | 95 | 39.97 | 11.6 | 389 / 2 |
| default | 0 | 256 | 1,000 | 5147 / 7138 / 9111 / 30035 | 925 | 47.98 | 21.0 | 259 / 2 |
| default | 50 | 1 | 1,000 | 58 / 69 / 80 / 113 | 0 | 59.04 | 11.9 | 0 / 0 |
| default | 50 | 16 | 996 | 59 / 146 / 30063 / 32129 | 26 | cut at 60 | 12.7 | 56 / 19 |
| default | 50 | 64 | 1,000 | 329 / 2325 / 30094 / 38077 | 93 | 40.25 | 13.4 | 326 / 28 |
| default | 50 | 256 | 1,000 | 3579 / 5778 / 31465 / 35459 | 882 | 42.41 | 17.4 | 363 / 22 |

"Retried" counts lookups that took 2 seconds or more, the time at which
`resolve_object` repeats its request. "Over budget" counts requests a relay tried
to send on and could not.

## The three limits opened

On every interface of all four nodes: `announce_cap = 100`,
`bitrate = 1000000000`, and `ic_pr_burst_freq` and `ic_pr_burst_freq_new` at
1,000,000. No request was dropped.

| Stamps | RTT | In parallel | Resolved | p50 / p95 / p99 / max, ms | Retried | Total s | CPU s |
|---|---|---:|---:|---|---:|---:|---:|
| off | 0 | 1 | 1,000 | 0.9 / 1.3 / 1.6 / 14 | 0 | 0.98 | 1.2 |
| off | 0 | 16 | 1,000 | 3.1 / 4.9 / 6.3 / 7.3 | 0 | 0.21 | 0.6 |
| off | 0 | 64 | 1,000 | 12 / 16 / 17 / 18 | 0 | 0.20 | 0.7 |
| off | 0 | 256 | 1,000 | 83 / 87 / 87 / 90 | 0 | 0.30 | 1.0 |
| off | 50 | 1 | 1,000 | 54 / 55 / 55 / 56 | 0 | 53.78 | 2.1 |
| off | 50 | 16 | 1,000 | 55 / 58 / 60 / 60 | 0 | 3.49 | 1.0 |
| off | 50 | 64 | 1,000 | 57 / 60 / 67 / 69 | 0 | 0.92 | 0.9 |
| off | 50 | 256 | 1,000 | 91 / 132 / 149 / 152 | 0 | 0.38 | 1.1 |
| default | 0 | 1 | 1,000 | 8.2 / 23 / 33 / 48 | 0 | 9.99 | 10.5 |
| default | 0 | 16 | 1,000 | 164 / 230 / 280 / 313 | 0 | 10.49 | 11.8 |
| default | 0 | 64 | 1,000 | 651 / 806 / 981 / 1090 | 0 | 10.18 | 11.6 |
| default | 0 | 256 | 1,000 | 5030 / 7042 / 8163 / 8307 | 915 | 18.11 | 20.4 |
| default | 50 | 1 | 1,000 | 57 / 68 / 75 / 87 | 0 | 58.68 | 11.5 |
| default | 50 | 16 | 1,000 | 167 / 227 / 266 / 313 | 0 | 10.52 | 11.8 |
| default | 50 | 64 | 1,000 | 655 / 805 / 1230 / 1345 | 0 | 10.36 | 11.8 |
| default | 50 | 256 | 1,000 | 4678 / 5836 / 6272 / 6501 | 904 | 16.44 | 18.6 |

With default stamps the client's mining sets the pace: about 10 seconds of CPU for
two stamps per lookup, one at a time. At 256 in parallel the queue for it is
longer than 2 seconds, which causes the retries.

All three are needed. Private mesh, 64 in parallel, cut at 10 seconds:

| Left at its default | Resolved | Dropped at |
|---|---:|---|
| `bitrate` | 963 | budget of both relays |
| `announce_cap` | 962 | budget of both relays |
| `ic_pr_burst_freq`, `_new` | 990 | the owner's queue of eight |

These settings also stop pacing ordinary announces on those interfaces, so they
suit a fast private network, not a slow or public one.

## Spacing the lookups instead

Private mesh, defaults everywhere, lookups started 5 ms apart:

| | Resolved | p99 ms | max ms | Total s |
|---|---:|---:|---:|---:|
| Lookup, no delay | 1,000 | 1.5 | 8.3 | 5.3 |
| Resolve, Link, READ at 50 ms | 1,000 | 57 | 30,057 | 35.2 |

The budget is large enough for 1,000 lookups in 5 seconds; only the bursts are
not. Spacing at the client does not cover the second relay: it dropped four that
arrived too close together, and they waited up to 30 seconds.

## One Link and one READ per object

Private mesh, 64 in parallel, cut at 10 seconds. The client opens an identified
Link to each resolved object, READs its 320-byte revision and checks signature
and revision ID.

| Limits | RTT | Read | Total s | Link p50 / p99 ms | READ p50 / p99 ms |
|---|---:|---:|---:|---|---|
| default | 0 | 211 | cut at 10 | 0.9 / 1.6 | 0.5 / 0.8 |
| default | 50 | 136 | cut at 10 | 53 / 55 | 53 / 54 |
| opened | 0 | 1,000 | 0.87 | 19 / 36 | 19 / 35 |
| opened | 50 | 1,000 | 2.64 | 56 / 63 | 53 / 62 |

## Announces at the same time

A fifth node behind `relay-near` announced a new destination every 3 seconds, in
the direction of the lookups and with the default limits.

| | Announces heard by the owner | Delay p50 / max |
|---|---:|---|
| No lookups, 4 runs | 60 of 60 | 2.0 / 4.0 s |
| 64 lookups in parallel, 3 runs | 45 of 45 | 2.0 / 4.0 s |

Lookups do not starve announces. An announce over the budget is queued, a lookup
is dropped, and while an announce waits no lookup passes. Announces do slow
lookups: 20 to 43 were resolved within 60 seconds, against 126 without them.

## Owner memory

One fresh process per count. RSS after creating the transport and one object, then
after registering the rest, then after an `OwnerService` holds as many signed
first revisions.

| Objects | Before KiB | Registered KiB | Served KiB |
|---:|---:|---:|---:|
| 0 | 6,788 | 6,788 | 6,788 |
| 1,000 | 6,708 | 8,036 | 10,152 |
| 10,000 | 6,528 | 19,008 | 38,516 |

About 1.3 KB per registered object, and 2.0 KB more for its owner state and one
320-byte revision. Links are not included.

## Method

- All nodes are `rns-transport` transports on one Tokio runtime in one process, on
  loopback TCP with no-delay on, built with `--release`. Each case has a process
  of its own.
- The nodes are set up with the calls `reticulumd` makes for
  `docs/examples/network-stamps/private-mesh.toml`, or for the default profile
  with `always_stamp_lrs = false`. The relays have transport on and
  `recursive_prs = true`.
- Control: with `recursive_prs` off, 0 of 20 lookups succeeded.
- "RTT 50" adds 25 ms in each direction between the two relays, in a proxy that
  does not limit bandwidth.
- `resolve_object` sent two requests per lookup in these runs, the second at once.
  The relays ignore it unless the first was dropped. With one request per lookup
  (#862) the results were similar, except for default stamps one at a time
  without delay: 111 of 1,000 in 60 seconds instead of 1,000. There the
  accidental second request, mined a few milliseconds later, often got through
  where the first was dropped.

## Limits

- CPU seconds cover all four nodes and the harness.
- One client, one owner, one path. No radio, packet loss, slow link or Python
  relay. Loopback answers in under a millisecond, which is harder on the budget
  than a real network.
- The interfaces were new, so the lower limits for the first two hours applied.
- Results with the default limits depend on when requests meet and differ between
  runs.

## Repeat it

```sh
cargo run --release --locked -p rdo-core --features rns,binding-v1 --example two_relay_lookup          # a selection, about a minute
cargo run --release --locked -p rdo-core --features rns,binding-v1 --example two_relay_lookup -- full  # every table here, about 25 minutes
cargo run --release --locked -p rdo-core --features rns,binding-v1 --example two_relay_lookup -- limit=590  # one case, as JSON
```

`tests/rns_multi_hop_lookup.rs` keeps the fast regression with four objects.
