#!/usr/bin/env bash
# Five-minute two-peer Fabric demo on published release binaries.
#
# Starts two isolated loopback peers with disposable identities and storage,
# sends an encrypted LXMF message and checks its delivery receipt, then stops
# the receiver, queues a second message, restarts the receiver and checks that
# the queued message is delivered exactly once. No radio hardware, external
# infrastructure or Rust toolchain is needed.
#
# Usage:
#   fabric-demo.sh                       download the latest release and run
#   fabric-demo.sh --release 0.19.0      download that release and run
#   fabric-demo.sh --bin-dir DIR         use reticulumd and lxmf from DIR
#   fabric-demo.sh --hold ...            keep both peers up after the checks
#                                        for the Rust consumer example
#   fabric-demo.sh --report FILE ...     also write the result as JSON
#   fabric-demo.sh --timeout SECS ...    per-step timeout (default 60)
#
# Exit status: 0 when every check passed, 1 when a check failed or timed out,
# 2 for a usage error, 130/143 when interrupted. Processes and temporary
# state are removed in every case; nothing outside the temporary directory is
# read or written, and existing Reticulum or LXMF configuration is untouched.
#
# Supported hosts: Linux (x86_64, aarch64, armv7) and macOS (x86_64, arm64)
# with bash 3.2 or newer, curl, perl and sha256sum or shasum. Windows is not
# supported (the daemons' local RPC uses Unix sockets).
set -euo pipefail

repo="FreeTAKTeam/LXMF-rs"
release="latest"
bin_dir=""
hold=0
report=""
step_timeout=60

usage() {
  sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --release) release="${2:?--release needs a version}"; shift 2 ;;
    --bin-dir) bin_dir="${2:?--bin-dir needs a directory}"; shift 2 ;;
    --hold) hold=1; shift ;;
    --report) report="${2:?--report needs a file}"; shift 2 ;;
    --timeout) step_timeout="${2:?--timeout needs seconds}"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "fabric-demo: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done
if ! [[ "$step_timeout" =~ ^[0-9]+$ ]] || [[ "$step_timeout" -lt 1 ]]; then
  echo "fabric-demo: --timeout must be a positive number of seconds" >&2
  exit 2
fi
if [[ -n "$report" ]]; then
  report_dir="$(cd "$(dirname "$report")" && pwd)" || {
    echo "fabric-demo: report directory does not exist: $(dirname "$report")" >&2
    exit 2
  }
  report="$report_dir/$(basename "$report")"
fi
for tool in curl perl; do
  if ! command -v "$tool" > /dev/null 2>&1; then
    echo "fabric-demo: $tool is required" >&2
    exit 2
  fi
done

now_ms() { perl -MTime::HiRes=time -e 'printf "%d\n", time() * 1000'; }
log() { printf '[%6.1fs] %s\n' "$(perl -e "print ((\$ARGV[0] - $start_ms) / 1000)" "$(now_ms)")" "$*"; }
start_ms="$(now_ms)"

# Under /tmp rather than $TMPDIR: macOS's per-user TMPDIR is long enough that
# reticulumd's private RPC socket staging path exceeds the Unix socket limit.
work_dir="$(mktemp -d /tmp/fabric-demo.XXXXXX)"
pids=()
interrupted=0
passed=0

cleanup() {
  local status=$?
  trap - EXIT INT TERM
  for pid in "${pids[@]:-}"; do
    [[ -n "$pid" ]] && kill "$pid" 2> /dev/null || true
  done
  for pid in "${pids[@]:-}"; do
    [[ -n "$pid" ]] && wait "$pid" 2> /dev/null || true
  done
  if [[ $status -ne 0 && $interrupted -eq 0 ]]; then
    for node in sender receiver; do
      if [[ -f "$work_dir/$node/daemon.log" ]]; then
        echo "--- $node daemon log (last 30 lines)" >&2
        tail -n 30 "$work_dir/$node/daemon.log" >&2 || true
      fi
    done
  fi
  rm -rf "$work_dir"
  exit "$status"
}
on_signal() {
  interrupted=1
  echo "fabric-demo: stopping peers and removing $work_dir" >&2
  # After a passing run, Ctrl-C is how --hold ends, so it is not a failure.
  if [[ $passed -eq 1 ]]; then exit 0; fi
  exit "$1"
}
trap cleanup EXIT
trap 'on_signal 130' INT
trap 'on_signal 143' TERM

fail() {
  echo "fabric-demo: FAILED: $*" >&2
  write_report "failed" "$*"
  exit 1
}

# ---------------------------------------------------------------- binaries

platform() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os/$arch" in
    Linux/x86_64) echo "linux-x86_64" ;;
    Linux/aarch64|Linux/arm64) echo "linux-aarch64" ;;
    Linux/armv7l) echo "linux-armv7" ;;
    Darwin/x86_64) echo "macos-x86_64" ;;
    Darwin/arm64) echo "macos-aarch64" ;;
    *) return 1 ;;
  esac
}

sha256_check() {
  if command -v sha256sum > /dev/null 2>&1; then
    sha256sum --check --ignore-missing --quiet SHA256SUMS.txt
  else
    local expected actual
    expected="$(awk -v f="$1" '$2 == f || $2 == "*" f { print $1 }' SHA256SUMS.txt)"
    actual="$(shasum -a 256 "$1" | awk '{ print $1 }')"
    [[ -n "$expected" && "$expected" == "$actual" ]]
  fi
}

download_release() {
  local target base sums archive name
  target="$(platform)" || fail "no published archive for $(uname -s) $(uname -m)"
  if [[ "$release" == "latest" ]]; then
    base="https://github.com/$repo/releases/latest/download"
  else
    base="https://github.com/$repo/releases/download/v${release#v}"
  fi
  mkdir -p "$work_dir/release"
  # Since v0.20.0 the macOS archives are attached by a separate workflow and are
  # listed in SHA256SUMS-macos.txt; older releases list them in SHA256SUMS.txt.
  local -a sums_names=(SHA256SUMS.txt)
  [[ "$target" == macos-* ]] && sums_names=(SHA256SUMS-macos.txt SHA256SUMS.txt)
  (
    cd "$work_dir/release"
    for name in "${sums_names[@]}"; do
      curl -fsSL --retry 3 -o SHA256SUMS.txt "$base/$name" && exit 0
    done
    exit 1
  ) || fail "could not download ${sums_names[*]} from $base"
  sums="$work_dir/release/SHA256SUMS.txt"
  archive="$(awk -v t="_$target.tar.gz" 'index($2, t) && $2 ~ /^\*?fabric_/ { sub(/^\*/, "", $2); print $2; exit }' "$sums")"
  [[ -n "$archive" ]] || fail "release has no archive for $target"
  log "downloading $archive"
  (
    cd "$work_dir/release"
    curl -fsSL --retry 3 -o "$archive" "$base/$archive"
    sha256_check "$archive"
  ) || fail "download or checksum of $archive failed"
  mkdir -p "$work_dir/release/fabric"
  tar -xzf "$work_dir/release/$archive" -C "$work_dir/release/fabric"
  bin_dir="$work_dir/release/fabric/bin"
  release_name="$archive"
  log "checksum verified; binaries in a temporary directory"
}

release_name=""
if [[ -z "$bin_dir" ]]; then
  download_release
else
  bin_dir="$(cd "$bin_dir" && pwd)" || fail "no such directory: $bin_dir"
  release_name="local binaries"
fi
for binary in reticulumd lxmf; do
  [[ -x "$bin_dir/$binary" ]] || fail "$bin_dir/$binary is missing or not executable"
done

# ------------------------------------------------------------------ peers

json_get() {
  # json_get EXPR < json: evaluate a Perl expression on the decoded document
  # ($d), printing the result or nothing when it is undefined.
  perl -MJSON::PP -e '
    local $/; my $text = <STDIN>; my $d = eval { JSON::PP->new->decode($text) };
    exit 0 unless defined $d;
    my $v = eval $ARGV[0]; print $v if defined $v;' "$1"
}

free_port() {
  local port tries=0
  while [[ $tries -lt 50 ]]; do
    port=$(( 40000 + (RANDOM % 20000) ))
    if ! (exec 3<> "/dev/tcp/127.0.0.1/$port") 2> /dev/null; then
      echo "$port"
      return 0
    fi
    tries=$(( tries + 1 ))
  done
  return 1
}

port="$(free_port)" || fail "no free loopback port"
nonce="$(perl -e 'printf "%08x", int(rand(0xffffffff))')"
mkdir -p "$work_dir/receiver" "$work_dir/sender" "$work_dir/home"
printf '[[interfaces]]\ntype = "tcp_server"\nenabled = true\nname = "demo-receiver"\nhost = "127.0.0.1"\nport = %s\n' \
  "$port" > "$work_dir/receiver/config.toml"
printf '[[interfaces]]\ntype = "tcp_client"\nenabled = true\nname = "demo-to-receiver"\nhost = "127.0.0.1"\nport = %s\n' \
  "$port" > "$work_dir/sender/config.toml"

receiver_pid=""
sender_pid=""
start_peer() {
  local node="$1"
  # HOME and XDG paths point into the temporary directory so nothing the
  # daemon might default to can touch the user's own configuration.
  HOME="$work_dir/home" XDG_CONFIG_HOME="$work_dir/home/.config" \
  XDG_DATA_HOME="$work_dir/home/.local/share" XDG_CACHE_HOME="$work_dir/home/.cache" \
    "$bin_dir/reticulumd" --config "$work_dir/$node/config.toml" \
      --identity "$work_dir/$node/identity" --db "$work_dir/$node/node.db" \
      --rpc-unix "$work_dir/$node.sock" --announce-interval-secs 2 \
      >> "$work_dir/$node/daemon.log" 2>&1 &
  pids+=("$!")
  if [[ "$node" == receiver ]]; then receiver_pid="$!"; else sender_pid="$!"; fi
}

peers_alive() {
  local pid
  for pid in $sender_pid $receiver_pid; do
    kill -0 "$pid" 2> /dev/null || fail "reticulumd (pid $pid) exited unexpectedly"
  done
}

rpc() {
  local node="$1"
  shift
  "$bin_dir/lxmf" --rpc "unix:$work_dir/$node.sock" --output json "$@"
}

wait_until() {
  # wait_until DESCRIPTION COMMAND...: retry COMMAND until it succeeds or the
  # step timeout passes.
  local what="$1" deadline
  shift
  deadline=$(( $(now_ms) + step_timeout * 1000 ))
  until "$@"; do
    peers_alive
    [[ $(now_ms) -lt $deadline ]] || fail "timed out after ${step_timeout}s waiting for $what"
    sleep 0.25
  done
}

destination_hash() {
  local hash
  hash="$(sed -n 's/.*delivery destination hash=\([0-9a-f]\{32\}\).*/\1/p' "$work_dir/$1/daemon.log" | tail -n 1)"
  [[ -n "$hash" ]] && printf '%s' "$hash"
}
has_hash() { destination_hash "$1" > /dev/null; }
rpc_ready() { rpc "$1" start > /dev/null 2>&1; }

# Every poll is appended to one file per peer, so receipts and inbound
# messages are counted over the whole run, including across the receiver
# restart. Events are keyed by runtime and event id, so an event returned by
# two polls is counted once; two inbound events for one message are a
# duplicate delivery.
poll() {
  local node="$1" cursor="" out next args=()
  if [[ -f "$work_dir/$node/cursor" ]]; then cursor="$(cat "$work_dir/$node/cursor")"; fi
  if [[ -n "$cursor" ]]; then args=(--cursor "$cursor"); fi
  out="$(rpc "$node" poll --max 256 ${args[@]+"${args[@]}"} 2> /dev/null)" || return 0
  printf '%s\n' "$out" >> "$work_dir/$node/events.jsonl"
  next="$(printf '%s' "$out" | json_get '$d->{result}{next_cursor}')"
  if [[ -n "$next" ]]; then printf '%s' "$next" > "$work_dir/$node/cursor"; fi
}

count_inbound() {
  # count_inbound CONTENT: inbound events on the receiver carrying CONTENT.
  DEMO_MATCH="$1" perl -MJSON::PP -ne '
    my $d = eval { JSON::PP->new->decode($_) } or next;
    for my $e (@{ $d->{result}{events} || [] }) {
      next unless ($e->{event_type} // "") eq "inbound";
      next if $seen{ ($e->{runtime_id} // "") . "/" . ($e->{event_id} // "") }++;
      my $m = $e->{payload}{message} or next;
      $n++ if ($m->{content} // "") eq $ENV{DEMO_MATCH};
    }
    END { print $n // 0 }' < "$work_dir/receiver/events.jsonl"
}

inbound_encrypted() {
  DEMO_MATCH="$1" perl -MJSON::PP -ne '
    my $d = eval { JSON::PP->new->decode($_) } or next;
    for my $e (@{ $d->{result}{events} || [] }) {
      my $m = $e->{payload}{message} or next;
      next unless ($m->{content} // "") eq $ENV{DEMO_MATCH};
      my $f = $m->{fields}{_lxmf} || {};
      print(($f->{transport_encrypted} ? $f->{transport_encryption} // "yes" : "no"), "\n");
      exit 0;
    }' < "$work_dir/receiver/events.jsonl"
}

receipt_mode() {
  # receipt_mode MESSAGE_ID: "method/delivery_kind" from the sender's receipt.
  DEMO_MATCH="$1" perl -MJSON::PP -ne '
    my $d = eval { JSON::PP->new->decode($_) } or next;
    for my $e (@{ $d->{result}{events} || [] }) {
      next unless ($e->{event_type} // "") eq "receipt";
      my $p = $e->{payload} || {};
      next unless ($p->{message_id} // "") eq $ENV{DEMO_MATCH};
      print(($p->{method} // "unknown"), "/", ($p->{delivery_kind} // "unknown"), "\n");
      exit 0;
    }' < "$work_dir/sender/events.jsonl"
}

message_state() {
  rpc sender status --message-id "$1" 2> /dev/null | json_get '$d->{result}{message}{state}'
}
delivered_once() {
  local id="$1" content="$2" state
  poll sender
  poll receiver
  state="$(message_state "$id")"
  [[ "$state" == failed || "$state" == expired || "$state" == cancelled ]] &&
    fail "message \"$content\" reached terminal state $state"
  [[ "$state" == delivered && "$(count_inbound "$content")" -ge 1 ]]
}

send() {
  local content="$1" out id
  out="$(rpc sender send --source "$sender_hash" --destination "$receiver_hash" \
    --delivery-method direct --content "$content")" || fail "send was rejected: $out"
  id="$(printf '%s' "$out" | json_get '$d->{result}{message_id}')"
  [[ -n "$id" ]] || fail "send returned no message id: $out"
  printf '%s' "$id"
}

has_receiver_path() {
  poll sender
  grep -q "\"peer\":\"$receiver_hash\"" "$work_dir/sender/events.jsonl"
}

# ------------------------------------------------------------------ report

results=()
write_report() {
  [[ -n "$report" ]] || return 0
  perl -MJSON::PP -e '
    my ($outcome, $detail, $total, $release, @rows) = @ARGV;
    my @steps = map { my @f = split /\t/; { step => $f[0], ms => $f[1] + 0,
      delivery_mode => $f[2], duplicates => $f[3] + 0, encryption => $f[4] } } @rows;
    my $os = `uname -s`; my $arch = `uname -m`; chomp($os, $arch);
    print JSON::PP->new->canonical->pretty->encode({
      schema => "fabric-two-peer-demo-v1", outcome => $outcome, detail => $detail,
      total_ms => $total + 0, release => $release,
      platform => "$os-$arch", steps => \@steps });' \
    "$1" "$2" "$(( $(now_ms) - start_ms ))" "$release_name" ${results[@]+"${results[@]}"} \
    > "$report" || echo "fabric-demo: could not write report $report" >&2
}

record() {
  # record STEP MS MODE DUPLICATES ENCRYPTION
  results+=("$(printf '%s\t%s\t%s\t%s\t%s' "$@")")
  log "$1: delivered in ${2} ms, mode $3, duplicates $4, encryption $5"
}

check_message() {
  # check_message STEP ID CONTENT SENT_MS
  local step="$1" id="$2" content="$3" sent_ms="$4" took inbound mode enc
  wait_until "delivery receipt for \"$content\"" delivered_once "$id" "$content"
  took=$(( $(now_ms) - sent_ms ))
  sleep 2 # let any duplicate arrive before it is counted
  poll receiver
  poll sender
  inbound="$(count_inbound "$content")"
  mode="$(receipt_mode "$id")"
  enc="$(inbound_encrypted "$content")"
  record "$step" "$took" "${mode:-unreported}" "$(( inbound - 1 ))" "${enc:-unreported}"
  [[ "$inbound" -eq 1 ]] || fail "\"$content\" arrived $inbound times"
  [[ "$enc" != "no" ]] || fail "\"$content\" arrived without transport encryption"
}

# ------------------------------------------------------------------- run

log "Fabric two-peer demo ($release_name)"
log "temporary state: $work_dir"
start_peer receiver
start_peer sender
wait_until "receiver identity" has_hash receiver
wait_until "sender identity" has_hash sender
receiver_hash="$(destination_hash receiver)"
sender_hash="$(destination_hash sender)"
wait_until "receiver RPC" rpc_ready receiver
wait_until "sender RPC" rpc_ready sender
log "receiver $receiver_hash listening on 127.0.0.1:$port; sender $sender_hash"
wait_until "an announce from the receiver" has_receiver_path
log "sender has a path to the receiver"

first="demo $nonce: hello from the sender"
sent_ms="$(now_ms)"
first_id="$(send "$first")"
check_message "online delivery" "$first_id" "$first" "$sent_ms"

log "stopping the receiver"
kill "$receiver_pid"
wait "$receiver_pid" 2> /dev/null || true
receiver_pid=""
rm -f "$work_dir/receiver.sock"

second="demo $nonce: queued while the receiver was offline"
sent_ms="$(now_ms)"
second_id="$(send "$second")"
sleep 3
poll sender
state="$(message_state "$second_id")"
[[ "$state" != delivered ]] || fail "queued message reported delivered while the receiver was offline"
log "second message queued; not delivered while the receiver is offline (state ${state:-unreported})"

log "restarting the receiver with the same identity and storage"
rm -f "$work_dir/receiver/cursor"
restart_ms="$(now_ms)"
start_peer receiver
wait_until "receiver RPC after restart" rpc_ready receiver
# Recovery time counts from the receiver's restart, not from the send.
check_message "offline recovery" "$second_id" "$second" "$restart_ms"

passed=1
write_report "passed" ""
log "PASS: encrypted message, delivery receipt and offline recovery verified"

if [[ $hold -eq 1 ]]; then
  cat << EOF

Both peers are still running. In another terminal:

  export LXMF_RPC_ENDPOINT=unix:$work_dir/sender.sock
  export LXMF_SOURCE=$sender_hash
  export LXMF_DESTINATION=$receiver_hash
  cargo run --manifest-path examples/two-peer-demo/consumer/Cargo.toml

Press Ctrl-C here to stop both peers and remove the temporary state.
EOF
  while true; do sleep 1; done
fi
