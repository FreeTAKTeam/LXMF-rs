# Daemon memory soak (#663, #709, #780)

`tools/scripts/resource_soak_663_attach.py` samples a `reticulumd` that is
already running and records the memory fields needed to attribute heap growth:

- `providers.heap.rust_allocated_bytes` (requested Rust heap, #710);
- every field of `providers.transport_tables`, including the per-table
  `*_estimated_bytes` added in #794 (`c1438f6`, first released in Fabric
  v0.18.0);
- the daemon's own `memory` block: `smaps_rollup` RSS, anonymous, swap and
  private dirty, plus cgroup v2 `memory.current`, swap, `memory.high`,
  `memory.max`, `memory.stat` anon/file and `memory.events`.

It starts and stops nothing and changes no daemon setting. Standard library
only, Python 3.8 or newer. It needs transport enabled on the daemon; with
transport off, `transport_tables` is absent and the report says so.

Each `/metrics` read walks the announce cache and path table under the handler
lock (the same walk `random_blob_count` already does), so keep the interval at
minutes, not seconds, on a large hub.

## Hub: 24-48 hours

Install the script and a timer next to any existing collector. Paths below
match the RCH Debian package (`--rpc-unix /run/rch/reticulumd.sock`); adjust
the socket and unit to the host.

```sh
sudo install -m 755 tools/scripts/resource_soak_663_attach.py /usr/local/bin/
sudo install -d -m 750 /var/lib/reticulumd-soak
```

`/etc/systemd/system/reticulumd-memory-soak.service`:

```ini
[Unit]
Description=Sample reticulumd memory fields for the #709 soak

[Service]
Type=oneshot
ExecStart=/usr/local/bin/resource_soak_663_attach.py sample --unix-socket /run/rch/reticulumd.sock --unit reticulumd.service --out /var/lib/reticulumd-soak/samples.jsonl --label hub
```

`/etc/systemd/system/reticulumd-memory-soak.timer`:

```ini
[Unit]
Description=Hourly reticulumd memory soak sample

[Timer]
OnBootSec=5min
OnUnitActiveSec=1h
AccuracySec=1min

[Install]
WantedBy=timers.target
```

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now reticulumd-memory-soak.timer
sudo systemctl start reticulumd-memory-soak.service   # first sample now
```

Hourly gives 24-48 points for the slope. `--unit` records the main PID,
`NRestarts` and the SHA-256 of `/proc/<pid>/exe`, so the report splits runs at
a restart or binary change and the release label comes from the running
binary. If `/metrics` needs a bearer token, put it in the unit's environment
and pass `--token-env NAME`; the token is never written to the samples.

Render the report at any time:

```sh
resource_soak_663_attach.py report /var/lib/reticulumd-soak/samples.jsonl
resource_soak_663_attach.py report /var/lib/reticulumd-soak/samples.jsonl --since 2026-12-18T00:00:00Z
```

The report gives a least-squares slope (MiB/h) for the heap, the sum of the
estimates, each estimate, process anon/swap and cgroup anon/file/swap, the
`memory.events` change, and the share of heap growth that the estimates
account for. If the summed estimates track the heap, the growing table is the
one with the largest slope. If they stay flat while the heap grows, the growth
is outside the transport tables; durable SDK state (`sdk_telemetry_points`,
`sdk_remote_commands`) is the open candidate named in #709.

The estimates are capacity x element size, not allocator measurements. The
duplicate filter rotates between two generations, so its estimate steps rather
than climbs; read its slope over at least one full rotation.

## Client node: 30 minutes (#780)

Repeat the 30-minute measurement from #780 on the new build, after about an
hour of uptime, one sample a minute:

```sh
resource_soak_663_attach.py sample --unix-socket /path/to/rpc.sock --pid "$(pidof reticulumd)" \
  --out ~/soak-780/samples.jsonl --count 31 --interval 60 --label client-780
resource_soak_663_attach.py report ~/soak-780/samples.jsonl --max-rows 31
```

Report it next to the first table in #780 (anonymous memory, announce cache
entries, path entries, `single_out_destinations`, `peer_crypto`,
`rust_allocated_bytes`).

## Stopping

```sh
sudo systemctl disable --now reticulumd-memory-soak.timer
```

The samples file stays in `/var/lib/reticulumd-soak/`.
