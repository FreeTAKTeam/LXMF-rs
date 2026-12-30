#!/usr/bin/env bash
# Run the README "Send a first message" block verbatim against built binaries.
#
# Usage: tools/scripts/first_delivery_smoke.sh BIN_DIR
#
# BIN_DIR holds reticulumd and lxmf: the bin/ directory of an extracted release
# archive, or target/release after
# `cargo build --release -p reticulumd -p lxmf-cli`. The block runs in a fresh
# temporary directory with ./bin pointing at BIN_DIR, exactly as a reader runs
# it from an extracted release. The smoke fails unless the sender reports
# "delivered" and the receiver's event stream contains the message content.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 BIN_DIR" >&2
  exit 2
fi
bin_dir="$(cd "$1" && pwd)"
for binary in reticulumd lxmf; do
  if [[ ! -x "$bin_dir/$binary" ]]; then
    echo "first-delivery smoke: $bin_dir/$binary is missing or not executable" >&2
    exit 1
  fi
done

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
readme="$root_dir/README.md"
work_dir="$(mktemp -d)"
block="$work_dir/first-delivery.sh"

# Extract the first bash fence between the first-delivery markers.
awk '
  /<!-- first-delivery:start -->/ { inside = 1; next }
  /<!-- first-delivery:end -->/ { inside = 0 }
  inside && /^```bash$/ { fence = 1; next }
  inside && fence && /^```$/ { exit }
  inside && fence { print }
' "$readme" > "$block"
if [[ ! -s "$block" ]]; then
  echo "first-delivery smoke: README.md has no bash block between first-delivery markers" >&2
  exit 1
fi

cleanup() {
  local nodes="reticulumd --config node-[ab]/config.toml"
  pkill -f "$nodes" 2>/dev/null || true
  # A stopping node still writes its state, which would make the removal fail.
  for _ in {1..50}; do
    pgrep -f "$nodes" >/dev/null || break
    sleep 0.2
  done
  pkill -KILL -f "$nodes" 2>/dev/null || true
  rm -f /tmp/fabric-node-a.sock /tmp/fabric-node-b.sock
  rm -rf "$work_dir"
}
trap cleanup EXIT

ln -s "$bin_dir" "$work_dir/bin"
status=0
(cd "$work_dir" && timeout 120 bash -euo pipefail "$block") > "$work_dir/output.txt" 2>&1 || status=$?
cat "$work_dir/output.txt"

if [[ $status -ne 0 ]] \
  || ! grep -q '"state":"delivered"' "$work_dir/output.txt" \
  || ! grep -q '"content":"hello from node B"' "$work_dir/output.txt"; then
  echo "first-delivery smoke: the README block did not deliver its message (exit $status)" >&2
  for node in node-a node-b; do
    echo "--- $node/daemon.log (last 40 lines)" >&2
    tail -n 40 "$work_dir/$node/daemon.log" >&2 2>/dev/null || true
  done
  exit 1
fi
echo "first-delivery smoke: README block delivered a message between two local nodes"
