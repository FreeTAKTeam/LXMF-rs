# Cross-implementation Reticulum benchmarks

Tracking issue: #826. This page describes how Fabric (LXMF-rs) is compared with
other Reticulum implementations, how anyone can rerun the comparison from a clean
checkout, and what the results do not show. It extends the independent interop
and performance tooling (`independent_interop*.py`, `independent_performance.py`)
rather than replacing it.

There is no aggregate speed ranking. Each result belongs to one implementation,
one operation and one mode, with its own boundary. Results are not comparable
across operations or modes, and a cell that pairs two implementations measures
both of them at once.

## What is pinned

[`tools/benchmarks/cross-implementation.toml`](../../tools/benchmarks/cross-implementation.toml)
is the single machine-readable description of a run:

- **Implementations.** Revisions already pinned by the interop harness are
  referenced, not copied: rns-rs and Reticulum-Go come from
  `tools/interop/independent-implementations.toml`, Python RNS from its
  `python_reference`, Python LXMF from `tools/benchmarks/python_impl.toml`.
  Each carries its repository, version, full commit, toolchain and build
  command. Fabric is measured at the checked-out commit, recorded at run time.
  Ratspeak (rsReticulum/rsLXMF v1.6.1) and Prns (v0.3.8-hotfix.1) carry
  candidate commits read with `git ls-remote` on 2026-12-22; they have not
  been built or run here.
- **Operations**, each classified as RNS or LXMF, with the timed boundary.
- **Cells**: every (implementation, operation, mode) is `supported` (a runner
  measures it), `unsupported` (with the reason) or `pending` (with the reason).
- **Workload**: topology, payload sizes and content, delivery timeout,
  duplicate-settle time, observation method and cache state.
- **Stamp policy**: LXMF delivery cost 8 over the 3000-round workblock that
  both the pinned Python LXMF and Fabric mine over; RNS 1.6 network stamps off.
- **Profiles**: `smoke` (PR), `full` (30 cold runs, 1,000 local deliveries per
  supported mode, 30 throughput, recovery and stamp runs) and `stability`
  (24 hours, 3-hour warm-up, one sample per minute, one delivery each way per
  second).

Host hardware, kernel, CPU model and governor, memory, virtualisation, GitHub
runner image, `rustc`, `cargo`, Python, PyCA `cryptography` and Go versions are
read when the run starts and written to `run.json`. They are never hard-coded.

## What is measured

| Operation | Layer | Runner | Boundary |
|---|---|---|---|
| Cold start-up | RNS | `rns_rs_pair` | Process spawn to control plane ready, fresh storage. Fabric and rns-rs separately. |
| Path discovery | RNS | `rns_rs_pair` | Path request to path present at the requester, fresh nodes. |
| Link establishment | RNS | `rns_rs_pair` | Link request to Link active at both ends. |
| Throughput | RNS | `rns_rs_pair` | Prepared 1 MiB Resource dispatch to receiver SHA-256 evidence, both directions. |
| Local delivery | RNS | `rns_rs_pair` | Single-packet send to receiver observation, 1,000 per direction, sent one after another. |
| Recovery | RNS | `rns_rs_pair` | Fabric killed with SIGKILL and restarted with the same identity and port, to first packet delivered from rns-rs. |
| Stamp generation | LXMF | `stamps` | One delivery stamp per fresh process; workblock expansion included, process start excluded. Fabric and Python LXMF. |
| Memory stability | RNS | `stability` | Fixed-rate deliveries both ways for the whole duration; RSS and CPU of both processes per interval. |
| Multi-hop delivery | RNS | pending | Functional evidence only (`independent_interop_topology.py`). |
| LXMF local delivery | LXMF | pending | The lxmd harness restarts both daemons per sample. |

Each cell reports sample size, successes, failures (with the distinct failure
reasons), duplicates, p50, p95 (nearest rank, as the existing independent
harness), maximum, CPU time per process and peak RSS per process. Every attempt
is a sample; nothing is retried, and a failed prerequisite (for example a cold
start that never became ready) ends that run without inventing dependent
samples.

Duplicates are extra receptions of a payload the harness sent, counted after a
two-second settle. Fabric reports the decrypted payload; rns-rs's control API
records the encrypted packet, so deliveries to rns-rs are keyed by the packet
hash Fabric reported when sending.

CPU time and peak RSS come from `/proc/<pid>/stat` and `VmHWM` for the network
processes. Stamp children report their own `VmHWM` (for Python, the main
process only, not its stamp workers) and their CPU time comes from `wait4`,
which includes the Python stamp workers. `wait4`'s `ru_maxrss` is not used
because Linux carries the forking parent's memory into it across `exec`.

## Rerun from a clean checkout

Linux with Rust (the version in `rust-toolchain.toml`; CI uses 1.99.1),
Python 3.11 or later, git and network access to GitHub and crates.io:

```bash
git clone https://github.com/FreeTAKTeam/LXMF-rs.git && cd LXMF-rs
git checkout <commit>
python3 -m venv target/benchmark-venv
target/benchmark-venv/bin/pip install -r tools/benchmarks/python-reference-requirements.txt

# PR-sized smoke (a few minutes, mostly builds): proves the harness works.
target/benchmark-venv/bin/python tools/scripts/independent_benchmarks.py --profile smoke --strict

# Full run (about 4 minutes on a 4-core host after the builds).
target/benchmark-venv/bin/python tools/scripts/independent_benchmarks.py --profile full \
  --output target/benchmarks/full

# Recompute summary.json and summary.md from the raw samples and run.json alone.
python3 tools/scripts/independent_benchmark_summary.py target/benchmarks/full

# Stability: 24 hours by default; shorter runs for a check of the harness.
python3 tools/scripts/independent_benchmarks.py --profile stability \
  --duration-seconds 600 --warmup-seconds 120 --sample-interval-seconds 10
```

The runner clones rns-rs and the Python references at their pinned commits
(and refuses a dirty or mismatched checkout), builds rns-rs, the rns-rs control
adapter, the Fabric probe and the Fabric stamp example in release mode, and
writes under `--output`:

| File | Content |
|---|---|
| `run.json` | Resolved manifest, profile values, host record, command line |
| `raw.jsonl` | Every attempt and per-run process accounting |
| `summary.json`, `summary.md` | Per-cell statistics and the unsupported/pending list |
| `stability.json` | Time series and post-warm-up RSS slope (stability only) |
| `logs/`, `config/` | Process logs and generated configuration |

A second operator's rerun is accepted when it uses the same manifest and
commit, records its own host in `run.json`, and its `summary.md` is attached
to #826 next to the first run with any difference explained.

## CI

- **PR smoke** — `independent-interop.yml`, every run of the `rns-rs` leg, after the interop
  gate: `--profile smoke --strict` (3 cold runs, 20 deliveries per direction,
  2 throughput and recovery runs, 3 stamps per implementation). Strict mode
  fails on any failed sample or any selected cell that did not run. The
  summary is uploaded with the interop artifact and the raw data is in its
  tarball. Unit tests run through the existing `test_independent_*.py`
  discovery.
- **Full run** — `cross-implementation-benchmarks.yml`, weekly and on
  dispatch. `BENCHMARK_FULL_RUNNER` (a JSON label or label list) moves it to a
  dedicated host; by default it runs on `ubuntu-24.04`. The job recomputes the
  summary from the raw samples and uploads `run.json`, `raw.jsonl`, both
  summaries and a checksummed raw tarball.
- **Stability** — same workflow, monthly and on dispatch, never on PRs.
  GitHub-hosted jobs stop after six hours, so it runs on a self-hosted runner
  (`BENCHMARK_STABILITY_RUNNER`, default `["self-hosted","hil-linux"]`) with a
  27-hour job limit.

## Memory results and #816, #780

The stability run is a two-node loopback baseline: one heard destination, one
TCP connection, steady single packets. It shows whether Fabric's and rns-rs's
RSS drifts under constant light traffic after a three-hour warm-up (the same
warm-up #816 uses), reported as a least-squares slope in MiB per hour.

It does not reproduce either issue's load:

- #816 tracks the production hub on Fabric v0.19.0 (about 118 clients on a
  `tcp_server`, announce queues, `MemoryHigh` 768 MiB) after the announce-queue
  fix in #811. Announce queues stay near empty with two nodes, so a flat slope
  here says nothing about the hub; a rising slope here would be a separate,
  smaller leak worth its own issue.
- #780 is about memory per heard destination (a full announce packet kept in RAM
  per destination, up to 100,000). With one heard destination this run cannot
  show that cost. A per-destination comparison with Python and Go needs a
  workload that announces many destinations; it is not part of this increment.

## Radio and airtime-limited measurements

Radio results are not run in CI and are never mixed with loopback results. A
radio run uses its own protocol and its own report:

1. Two nodes with the same RNode firmware and radio parameters (frequency,
   bandwidth, spreading factor, coding rate, TX power) recorded in the report,
   in a fixed physical placement; the manifest's implementation pins apply.
2. Airtime is the limiting resource, so the unit of work is a fixed number of
   packets per hour within the regional duty-cycle limit, not a run as fast as
   possible. Record the duty-cycle budget and the computed airtime per packet.
3. Measure delivery ratio, duplicates, latency p50/p95 and announce/path
   overhead in bytes on air for each implementation in turn, interleaving
   implementations by hour to spread interference.
4. Publish raw logs, the RF parameters and the noise floor before and after the
   run. Report results per implementation only; do not compare with loopback.

The existing HIL workflows (`hil-nightly.yml`, `hil-release.yml`) provide the
lab; adding a radio benchmark profile there is follow-up work.

## Known limitations

- Fabric is paired with rns-rs only. Python RNS network cells, Reticulum-Go,
  Ratspeak and Prns are pending (see the manifest for each reason), so most of
  the issue's comparison matrix is still empty.
- Network timings include the harness's control-plane polling (1 ms, 10 ms in
  recovery) and its HTTP/JSON round trip, and the observing process's CPU time
  includes serving those polls. Both sides pay this, but not equally: Fabric is
  polled over a TCP JSON line, rns-rs over HTTP.
- `/proc` CPU time has clock-tick resolution (usually 10 ms), so short cold
  operations often read as zero CPU.
- Local deliveries are sent one after another, each after the previous one was
  observed; they measure latency, not saturation throughput.
- One host runs both processes. Default GitHub runners vary between runs; only
  results from the same run and host are comparable with each other.
- Stamp generation is deliberately not parallelism-matched: Python LXMF on
  Linux uses one worker process per CPU, Fabric uses one thread and keeps the
  workblock hash state between attempts. Compare CPU time as well as wall time.
- Recovery depends on rns-rs's TCP client reconnect interval, which dominates
  the measured time.

## Regressions and results favouring other ports

Findings are recorded here whether or not they favour Fabric. Local smoke and
full runs on a 4-core development VM (2026-12-22, Fabric `71028bd`, rns-rs
`6c6d79b`; not a published dataset) showed:

- **Fabric → rns-rs latency at low rates.** In a 60-second stability check (one
  packet each way per second) Fabric → rns-rs deliveries took about 44 ms at
  p50, against about 3 ms for rns-rs → Fabric. Back-to-back deliveries in the
  full profile took about 1.05 ms at p50 in both directions (1,000 each, no
  failures or duplicates). About 40 ms matches Linux's delayed-ACK
  minimum interacting with Nagle's algorithm. In that version Fabric's
  `TcpServer` left `TCP_NODELAY` unset on accepted streams, while rns-rs's TCP
  server sets it. Fabric now sets it on plain TCP by default (#861); this check
  has not been repeated since, so the cause is still unconfirmed here.
- **The published Link establishment time is a polling artefact.** The
  independent performance table on [`docs/performance.md`](../performance.md)
  gives 0.104 s for rns-rs → Fabric Link establishment. `independent_performance.py`
  waits for the Link with 100 ms polling (`rns_link` and `wait_until`'s
  default). With 1 ms polling the same Link took 3.06 ms at p50 over 30 cold
  runs. Its 1 MiB Resource timings carry up to 100 ms of the same polling
  granularity on the receiving side.
- **Stamp generation.** At cost 8, Fabric took 4.9 ms p50 on one thread and
  Python LXMF 415 ms p50 using all four CPUs (30 runs each, 0.33 s and 21.8 s
  total CPU). Fabric keeps the SHA-256 state of the 768,000-byte workblock between
  attempts; the pinned Python hashes the whole workblock for every attempt.
  This is an algorithmic difference, not a language one.

<!-- Add later findings below with date, commits, run artifact and profile. -->

## Second-operator rerun

Pending. No rerun by a second operator has been recorded yet.
