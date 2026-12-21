#!/usr/bin/env python3
"""Print LXMF 1.3.2 stamp vectors mined by the pinned Python reference.

LXMF 1.3.2 (`cabeb74`) mines delivery stamps, propagation stamps and peering
keys over the non-expanded workblock (`LXStamper.WORKBLOCK_EXPAND_ROUNDS*` =
0). The stamps are random, so the output is pasted into
`crates/libs/lxmf-core/src/stamp/mining_tests.rs` once and the reference
re-validates them on every run of this script.

Usage: generate_lxmf_1_3_2_stamp_vectors.py RETICULUM_1_6_2_DIR LXMF_1_3_2_DIR
"""
import hashlib
import subprocess
import sys
from pathlib import Path

RETICULUM_REFERENCE = "88bbf939a8e2a3b61f2504d011cfd685c9de290c"  # RNS 1.6.2
LXMF_REFERENCE = "15ca16fc37e7992cbc6c18cc936479befebad91c"  # LXMF 1.3.2


def check_head(path: Path, expected: str) -> None:
    head = subprocess.check_output(["git", "-C", str(path), "rev-parse", "HEAD"], text=True).strip()
    if head != expected:
        raise SystemExit(f"{path}: expected {expected}, got {head}")


def main() -> None:
    reticulum, lxmf = Path(sys.argv[1]), Path(sys.argv[2])
    check_head(reticulum, RETICULUM_REFERENCE)
    check_head(lxmf, LXMF_REFERENCE)
    sys.path[:0] = [str(reticulum), str(lxmf)]
    import RNS  # noqa: E402
    import LXMF.LXStamper as LXStamper  # noqa: E402

    RNS.loglevel = RNS.LOG_CRITICAL
    message_id = hashlib.sha256(b"lxmf 1.3.2 delivery vector").digest()
    lxm_data = hashlib.sha256(b"lxmf 1.3.2 propagation vector").digest() * 5  # > LXMF_OVERHEAD
    transient_id = RNS.Identity.full_hash(lxm_data)
    peering_id = hashlib.sha256(b"lxmf 1.3.2 peering vector").digest()[:16] * 2

    for name, material, cost in (("DELIVERY", message_id, 8.5), ("PROPAGATION", transient_id, 9.25), ("PEERING", peering_id, 7.75)):
        stamp, value = LXStamper.generate_stamp(material, cost)
        workblock = LXStamper.stamp_workblock(material)
        assert workblock == material, "LXMF 1.3.2 must mine over the non-expanded workblock"
        assert LXStamper.stamp_valid(stamp, cost, workblock)
        print(f"// {name}: cost {cost}, value {value}")
        print(f'const {name}_STAMP_HEX: &str = "{stamp.hex()}";')

    stamp, _ = LXStamper.generate_stamp(transient_id, 9.25)
    transient_id_check, _, _, _ = LXStamper.validate_pn_stamp(lxm_data + stamp, 9.25)
    assert transient_id_check == transient_id
    print(f'const PROPAGATION_LXM_DATA_HEX: &str = "{lxm_data.hex()}";')


if __name__ == "__main__":
    main()
