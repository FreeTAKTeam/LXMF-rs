#!/usr/bin/env python3
"""Generate RNS 1.6.1 stamped path request vectors from the pinned Python reference.

Each case is the data of a path request packet and what the reference's own
`Transport.parse_path_request` and `Transport.validate_pr_stamp` make of it at
one or more required stamp costs. Stamps and tags are random, so `--check`
re-judges the recorded requests instead of comparing bytes.
"""
import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

REFERENCE = "cff4d03fdbd6bfb63b765280cd944756ac5cce8d"
SOURCES = ("RNS/Stamps.py", "RNS/Transport.py", "RNS/Identity.py")
DEFAULT_OUTPUT = Path("crates/libs/test-support/fixtures/rns_1_6_1_path_request_stamps.json")
MINED_VALUE = 8.0  # Mined low so the vectors build quickly; the cost is what varies.


def load_reference(reference: Path):
    head = subprocess.check_output(["git", "-C", str(reference), "rev-parse", "HEAD"], text=True).strip()
    if head != REFERENCE:
        raise ValueError(f"expected Reticulum {REFERENCE}, got {head}")
    for source in SOURCES:
        committed = subprocess.check_output(["git", "-C", str(reference), "show", f"{REFERENCE}:{source}"])
        if (reference / source).read_bytes() != committed:
            raise ValueError(f"reference {source} differs from the pinned commit")
    sys.path.insert(0, str(reference))
    import RNS  # noqa: E402  (pinned reference on sys.path)

    RNS.loglevel = RNS.LOG_CRITICAL
    return RNS


def outcome(RNS, data: bytes, required: float) -> dict:
    """Mirrors the stamp branch of `Transport.inbound` for one request."""
    transport, stamps = RNS.Transport, RNS.Stamps
    result = {"required_fp": stamps.cost_to_fp(required)}
    allowed = (transport.PR_STAMPED_LENGTH, transport.PR_LENGTH, transport.PR_LEGACY_LENGTH)
    if len(data) > transport.PR_STAMPED_LENGTH or len(data) not in allowed:
        result["accepted"] = False
        return result
    destination, requester, tag, extension = transport.parse_path_request(data)
    result.update({
        "accepted": True,
        "destination": destination.hex(),
        "requester": None if requester is None else requester.hex(),
        "tag": tag.hex(),
        "extension": None if extension is None else extension.hex(),
        "marker": extension is not None and extension[0] == RNS.Identity.EXTPAYLOADMARKER,
        "stamp_ok": False,
        "value_fp": None,
    })
    if result["marker"]:
        stamp = extension[transport.PR_EXT_HEADERLENGTH:]
        result["stamp_ok"] = bool(transport.validate_pr_stamp(stamp, destination, tag, required_value=required))
        workblock = stamps.stamp_workblock(transport.pr_stamp_material(destination, tag), expand_rounds=0)
        result["value_fp"] = round(stamps.stamp_value(workblock, stamp) * stamps.COST_FP)
    return result


def mine(RNS, destination: bytes, tag: bytes) -> bytes:
    material = RNS.Transport.pr_stamp_material(destination, tag)
    stamp, _ = RNS.Stamps.generate_stamp(material, stamp_cost=MINED_VALUE, expand_rounds=0,
                                         size=RNS.Identity.STAMPLENGTH)
    return stamp


def generate(RNS) -> dict:
    marker = RNS.Identity.EXTPAYLOADMARKER
    dst, tid, tag = os.urandom(16), os.urandom(16), os.urandom(16)
    stamp = mine(RNS, dst, tag)
    relay_dst, relay_tag = os.urandom(16), os.urandom(16)
    relayed_stamp = mine(RNS, relay_dst, relay_tag)
    unstamped = dst + tid + tag
    cases = [
        ("stamped", unstamped + bytes([marker, 0x00]) + stamp, (15.8, MINED_VALUE, 5.0)),
        ("stamped_relayed_flag", relay_dst + tid + relay_tag + bytes([marker, 0xFF]) + relayed_stamp,
         (MINED_VALUE,)),
        ("relayed_unstamped", unstamped + bytes([marker, 0xFF]) + bytes(14), (15.8,)),
        ("forged_stamp", dst + tid + os.urandom(16) + bytes([marker, 0x00]) + stamp, (15.8,)),
        ("unrecognized_marker", unstamped + bytes([0xC0, 0x00]) + stamp, (0.0,)),
        ("unstamped", unstamped, (15.8,)),
        ("legacy_without_transport_id", dst + tag, (15.8,)),
        ("oversized", unstamped + bytes([marker, 0x00]) + stamp + b"\x00", (15.8,)),
        ("odd_length", unstamped + b"\x01\x02", (15.8,)),
    ]
    return {
        "reference": REFERENCE, "reference_version": "1.6.1", "mined_value": MINED_VALUE,
        "cases": [{"name": name, "data": data.hex(), "outcomes": [outcome(RNS, data, cost) for cost in costs]}
                  for name, data, costs in cases],
    }


def check(RNS, recorded: dict) -> None:
    if recorded["reference"] != REFERENCE:
        raise SystemExit("path request stamp vectors were made from another reference")
    for case in recorded["cases"]:
        data = bytes.fromhex(case["data"])
        for expected in case["outcomes"]:
            got = outcome(RNS, data, RNS.Stamps.cost_from_fp(expected["required_fp"]))
            if got != expected:
                raise SystemExit(f"path request case '{case['name']}' differs: {got} != {expected}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    RNS = load_reference(args.reference.resolve())
    if args.check:
        check(RNS, json.loads(args.output.read_text()))
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(generate(RNS), indent=1) + "\n")
    print("RNS 1.6.1 path request stamps: pinned Python reference vectors verified")


if __name__ == "__main__":
    main()
