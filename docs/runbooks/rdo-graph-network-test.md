# RDO graph over a network

Tests RDO Draft 0.4 as a graph on several machines: three Twins that own
objects, relationships and properties about each other's objects, a replica, a
client that runs the checks, and relays between them. The program is the example
`graph_network` of `rdo-core`. Every node is a process of its own, and one
machine or seven use the same commands.

```text
client -- relay-near -- relay-far -- twin-a, twin-b, twin-c, replica
```

## On one machine first

```sh
cargo build --release --locked -p rdo-core --features rns,sqlite --example graph_network
target/release/examples/graph_network local --quick --objects 30 --relationships 90 --properties 45  # 2 minutes
target/release/examples/graph_network local           # 1,200 objects, nodes killed: 9 minutes
```

It prints one line per check and ends with `PASS` or `FAIL`; the exit code says
the same. `local --help` lists the options: sizes, delay between the relays, stamp
profile, limits, a stock Python relay. `--keep DIR` keeps keys, logs and
`result.json`.

## On real machines

Tested on Linux only. Several nodes can share a machine. Two sites are best:
`relay-near` with the client, `relay-far` with the Twins. Copy the program to each
machine, or build it there. Below it is `graph_network`.

1. **Clocks.** Turn on NTP everywhere. A request lives 230 seconds and an owner
   refuses more than 300, so the first check fails above 60 seconds.
2. **Ports.** Only the relays listen: open one TCP port on each, 4242 below, to
   the nodes that connect to it. All other nodes only make outgoing connections
   and can be behind NAT.
3. **Create the keys**, once on each machine:

   ```sh
   graph_network init --role twin    --name twin-a     --dir twin-a      # also twin-b, twin-c
   graph_network init --role replica --name replica    --dir replica
   graph_network init --role relay   --name relay-near --dir relay-near  # also relay-far
   graph_network init --role client  --name client     --dir client
   ```

   `private.json` stays there, readable only by you (mode 0600). For other sizes give
   `--objects`, `--relationships` and `--properties` here and in step 4.
4. **Make the manifest.** Collect the seven `public.json` files on one machine.
   They hold no private keys.

   ```sh
   graph_network manifest --out manifest.json twin-a.json twin-b.json twin-c.json \
     replica.json relay-near.json relay-far.json client.json
   ```

   Copy `manifest.json` to every machine.
5. **Start**, in this order, and leave each running. `FAR` and `NEAR` are the
   addresses of the relays.

   ```sh
   graph_network relay   --dir relay-far  --manifest manifest.json --listen 0.0.0.0:4242
   graph_network relay   --dir relay-near --manifest manifest.json --listen 0.0.0.0:4242 --connect FAR:4242
   graph_network twin    --dir twin-a     --manifest manifest.json --connect FAR:4242   # also twin-b, twin-c
   graph_network replica --dir replica    --manifest manifest.json --connect FAR:4242
   ```

   Each prints `ready`. Add `2> NAME.log` to keep what goes wrong.
6. **Check**, on the client's machine:

   ```sh
   graph_network check --dir client --manifest manifest.json --connect NEAR:4242 --quick --json quick.json
   graph_network check --dir client --manifest manifest.json --connect NEAR:4242 --reset --json full.json
   ```

   First it waits, up to 15 minutes, until the Twins have offered their
   relationships to each other: about a minute on one machine.

   The second run kills Twins and restarts them by itself. `--reset` puts all
   nodes back to their first data; every run after the first needs it.

The nodes accept the client's test commands (reset, crash) over the network,
from its key only. Do not leave them running after the test.

### Settings to try

Use the same settings on every node. One run each, `--quick` first:

| Run | Options on every node |
|---|---|
| Private mesh | none (`--stamps off --limits default`) |
| With the default stamps | `--stamps default` (`always_stamp_lrs = false`) |
| Fast private network | `--limits open` (`announce_cap = 100`, `bitrate = 1000000000`, `ic_pr_burst_freq` and `ic_pr_burst_freq_new` = 1000000) |

`check` also takes `--pace`, the milliseconds between two lookups, and
`--parallel`. On a slow link use `--pace 100 --parallel 4` or more.

### Through your own relays

Leave out the test's relays: no `init`, no `public.json`, and connect the nodes to
your `reticulumd` or `rnsd` TCP interfaces instead. The relays must have
transport on and `recursive_prs = yes` on the interfaces; without it nothing is
found, because the test announces nothing.

A **stock Reticulum 1.6.2** relay drops every announce, path response and path
request without a stamp, and it cannot be told not to. The test's nodes then need

- `--stamps default`, and
- `--mine-stamps 25` on the Twins, the replica and any Fabric relay. That mines
  one stamp per object: 1.5 seconds each on two cores, 10 minutes for a Twin with
  400 objects, once. Stamps are kept in the node's directory. If you run the
  stock relay yourself, set `destination_cost = 8` on its interfaces and use
  `--mine-stamps 9`, which takes no time.
- `--settle 55` on `check`, because a stock relay holds back a lookup from its
  other side for 50 seconds.

A new stock interface passes only 3 lookups per second. Open its limits
(`announce_cap = 100`, `bitrate = 1000000000`, `ic_pr_burst_freq = 1000000`,
`ic_pr_burst_freq_new = 1000000`), or expect failures: with them closed,
objects were found only without the Twins' offers (`--no-offers`) and at one
lookup per second (`check --only 1,2 --pace 1000 --parallel 4`).

## Reading the result

| Checks | What they show |
|---|---|
| 0 | Every node answers and its clock is close enough |
| 1 to 3 | Objects, relationships and properties are found by hash alone, read on their own Links, and lead to each other across Twins |
| 4 | Many records over one Link, from the replica and from an owner |
| 5 to 7 | Who may change a relationship, races, an end that gets a new ID |
| 8 | The owner dies between the commit and the answer |
| 9 | A Twin is down |
| 10, 13 | From one object to all that names it, across owners, and who owns that |
| 11, 12 | Offers to the nodes of both ends, withdrawal, also for a node that was away or never had the relationship |
| 14, 15 | Forged and unwanted records, private objects |

Below the checks are times, then notes: failures with their cause, the
relationships between the pair of objects, and what each relay did with lookups.
A relay
sends a copy of each lookup to all its other connections. Far fewer copies than
that mean that its 2% announce limit dropped the rest. After failures in 2, some
in 10 follow from them, because the client compares with what it has read.

"Found again" in 8 and 9 needs a Fabric with #884. Without it both fail, and the
test then restarts its own relays, so that the checks after it still run.

**Send back** `quick.json`, `full.json`, the `.log` files, and for each run the
options and a line on the connection (Wi-Fi, LTE, VPN, distance).

## Results on one VM

24 December 2026, 4 cores. 1,200 objects: 300 objects, 600 relationships, 300
properties. RDO Draft 0.4 at `fb8e5d8`. The first run was the last one and had
the machine to itself. The others shared it with up to three more runs, so their
times are rough.

### With withdrawals that name their objects

29 December 2026, RDO-0004, the same kind of VM: 71 of 71, with two new checks for a
withdrawal that reaches a node before the relationship does. With the Twins and the
replica built from Fabric without RDO-0004 and a new client, everything but the
withdrawal passes (`--quick`, 46 of 47): each side refuses the other's.

### With path answers sent on time

26 December 2026, the same kind of VM. A relay that knows a path waits 400 ms, so
that nodes nearer to the object can answer first. The answer then left at the next
tick of a timer that ran once a second; now it leaves when the 400 ms are over.
That was the slow end of the lookups:

| Resolve, ms | p50 | p95 | p99 | max |
|---|---|---|---|---|
| All checks, before | 2.5 | 991 | 1,154 | 1,225 |
| All checks, now | 2.6 | 405 | 405 | 406 |
| `--quick --only 1 --rtt 60`, before | 65 | 981 | 1,002 | 1,032 |
| `--quick --only 1 --rtt 60`, now | 65 | 467 | 468 | 468 |
| `relay-near` stock RNS 1.6.2, `--only 1,2,3`, now | 9.4 | 415 | 422 | 443 |
| `relay-far` stock RNS 1.6.2, `--only 1,2,3`, now | 9.4 | 991 | 1,035 | 1,180 |

- All checks pass before and after: 69 of 69. With a stock relay the checks of the
  table pass, 12 of 12.
- A stock relay checks its answers once a second too, so behind one that knows the
  path the slow end stays. The runs with a stock relay had `--limits open`,
  `--stamps default`, `--python-cost 8`, `--mine-stamps 9` and `--settle 55`.
- "Needed a second request" counts lookups of 2 seconds or more, whatever the
  cause. When `relay-far` was stopped for 3.3 seconds in the middle, all 16 lookups
  under way took 3.2 to 3.3 seconds. So a pause of the connection shows up as
  `--parallel` slow lookups.

### With #884

#884 makes relays queue lookups that are over their announce budget, and give up on
an unanswered Link request after 6 seconds per hop. Here with three Twins:

| Run | Lines passed | Resolve p50 / p99 ms | Link | READ | Lookup | Commit p50 |
|---|---|---|---|---|---|---|
| Defaults, no stamps | 69 of 69 | 2.8 / 1,154 | 3.6 / 7.1 | 4.3 / 9.0 | 7.5 / 16 | 2.1 |
| Default stamps | 69 of 69 | 9.3 / 1,174 | 4.1 / 8.4 | 6.3 / 34 | 12 / 74 | 2.4 |
| `relay-near` stock RNS 1.6.2, limits open | 68 of 68 | 11 / 1,022 | 7.8 / 18 | 9.5 / 24 | 15 / 69 | 1.9 |
| `relay-far` stock RNS 1.6.2, limits open, 3 runs | 68 of 68 | 8.8 / 1,400 | 5.3 / 14 | 6.8 / 19 | 10 / 64 | 2.1 |
| `relay-near` stock, default limits, `--quick --pace 500` | 47 of 49 | 9.2 / 1,270 | 2.0 / 3.8 | 2.3 / 7.7 | 2.5 / 31 | 2.0 |

- All 400 objects of a restarted Twin are found again within 2 seconds, asked for
  at once, and the first one within 3. It was 34 and 32 before #889, because the
  first Link to each object failed. `relay-far` now holds a Link request whose
  path ended at the old connection and asks for a new path. It can't see that a
  node is gone while its connection looks open, as on radio or after a power cut:
  there it still takes about 30 seconds.
- 64 lookups at once with the default limits, `--no-offers`: 1,200 of 1,200 found,
  p99 170 ms, instead of 1,112. No relay dropped one.
- **Behind a stock `relay-far` a restarted Twin can take one more try:** 62 seconds
  instead of 31, for one of the two Twins in each of three runs. The test allows
  90 for that reason. It allowed 45 before #884.
- **A stock relay still drops lookups that are over its budget.** With the default
  limits and a stock `relay-near`, two lookups a second found 161 of 165 objects,
  and 64 at once 1 of 1,008, as before. Give the stock relay a higher
  `announce_cap` or `bitrate`, or pace the client.

### Before #884

These runs did not yet read every object of a restarted Twin, so they have two
lines less.

| Run | Lines passed | Resolve p50 / p99 ms | Link | READ | Lookup | Commit p50 |
|---|---|---|---|---|---|---|
| Defaults, no stamps | 65 of 67 | 2.7 / 1,155 | 2.4 / 5.8 | 4.2 / 18 | 6.7 / 15 | 2.2 |
| The same, 50 ms round trip | 65 of 67 | 55 / 1,243 | 54 / 57 | 54 / 83 | 56 / 65 | 54 |
| Default stamps | 65 of 67 | 11 / 4,023 | 2.6 / 5.9 | 4.3 / 16 | 6.1 / 59 | 1.4 |
| Limits open, no stamps | 65 of 67 | 3.8 / 1,004 | 2.6 / 5.7 | 3.6 / 20 | 5.7 / 12 | 1.1 |
| Limits open, 50 ms | 65 of 67 | 56 / 1,344 | 54 / 56 | 54 / 57 | 57 / 74 | 55 |
| Limits open, default stamps | 65 of 67 | 37 / 1,056 | 2.8 / 6.3 | 3.4 / 7.4 | 7.8 / 73 | 1.4 |
| `relay-near` stock RNS 1.6.2, limits open, `--quick` | 49 of 49 | 70 / 1,084 | 4.6 / 8.1 | 5.4 / 11 | 9.0 / 51 | 1.6 |
| `relay-far` stock RNS 1.6.2, limits open, `--quick` | 49 of 49 | 50 / 1,042 | 4.2 / 8.4 | 4.7 / 10 | 8.8 / 60 | 1.9 |

- The two failures in every full run are the same: **a restarted Twin is not
  found again within the 45 seconds then allowed.** `relay-near` keeps the path to the old
  connection until the Link request it passed on expires, after 600 seconds; stock
  Reticulum waits 6 seconds per hop. In a run that waited, the object came back after 648
  seconds. By then the lost request had expired, and its retry was REJECTED instead
  of APPLIED. With a stock `relay-near` the Twin was found after 31 seconds.
- Restarts behind a stock relay, 165 objects, limits open: 39 of 40 lines with a
  stock `relay-near`, 38 of 40 with a stock `relay-far`. The cause is the same.
  Every object of a restarted Twin has a path of its own, so the first Link to
  each one can fail, also after another object of that Twin was found again.
- A relay that already knew a path answered up to 1.4 seconds after the request,
  which is the resolve p99. With `--no-offers` no relay knows any path: 1,200 of 1,200, p99
  2.9 ms.
- 64 lookups at once with the default limits: 1,112 of 1,200 found in 40 seconds
  each. `relay-near` sent 6,154 copies where 32,295 were due.
- Behind a stock relay nothing works without stamps, or with `--stamps default`
  alone: a path response has no stamp unless one was mined before.

One VM does not show packet loss, slow or asymmetric links, NAT, clocks that
differ, power loss, or real relays with other traffic.
