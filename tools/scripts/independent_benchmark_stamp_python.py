#!/usr/bin/env python3
"""Time one Python LXMF delivery-stamp generation in this fresh process (#826).

Run with PYTHONPATH pointing at the pinned Python Reticulum and LXMF
checkouts. The timed boundary is `LXStamper.generate_stamp`, which includes
expanding the workblock and, on Linux, its worker processes.
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

from python_impl_benchmarks import verify_module_revision


def peak_rss_bytes() -> int | None:
    """This process's VmHWM; stamp worker processes are not included."""
    status = Path("/proc/self/status")
    if not status.is_file():
        return None
    for line in status.read_text(encoding="utf-8").splitlines():
        if line.startswith("VmHWM:"):
            return int(line.split()[1]) * 1024
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("message_id_hex")
    parser.add_argument("cost", type=int)
    parser.add_argument("--expected-rns-ref")
    parser.add_argument("--expected-lxmf-ref")
    parser.add_argument("--expand-rounds", type=int, required=True)
    args = parser.parse_args()

    import RNS
    import LXMF
    from LXMF import LXStamper
    from RNS.Cryptography import Provider as crypto_provider

    if crypto_provider.PROVIDER != crypto_provider.PROVIDER_PYCA:
        raise SystemExit(f"RNS crypto backend is {crypto_provider.backend()!r}; install `cryptography`")
    verify_module_revision("RNS", Path(RNS.__file__).resolve(), args.expected_rns_ref)
    verify_module_revision("LXMF", Path(LXMF.__file__).resolve(), args.expected_lxmf_ref)
    if LXStamper.WORKBLOCK_EXPAND_ROUNDS != args.expand_rounds:
        raise SystemExit(
            f"pinned LXMF mines over {LXStamper.WORKBLOCK_EXPAND_ROUNDS} rounds, "
            f"manifest pins {args.expand_rounds}"
        )
    message_id = bytes.fromhex(args.message_id_hex)
    started = time.perf_counter()
    stamp, value = LXStamper.generate_stamp(message_id, args.cost)
    seconds = time.perf_counter() - started
    workblock = LXStamper.stamp_workblock(message_id)
    if stamp is None or not LXStamper.stamp_valid(stamp, args.cost, workblock):
        raise SystemExit("generated stamp does not validate")
    print(json.dumps({
        "seconds": seconds,
        "value": value,
        "stamp_bytes": len(stamp),
        "cost": args.cost,
        "peak_rss_bytes": peak_rss_bytes(),
    }))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
