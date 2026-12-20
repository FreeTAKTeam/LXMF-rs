#!/usr/bin/env python3
"""Generate RNS 1.6.1 stamped Link request vectors from the pinned Python reference.

Each case is the key pair a Link request carries and what the reference's own
`Link.validate_request` computes from it at one or more required costs: the
value of the X25519 key over the destination hash and the Ed25519 key, and
whether it meets the cost. Keys are random, so `--check` re-judges the
recorded keys instead of comparing bytes.
"""
import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

REFERENCE = "cff4d03fdbd6bfb63b765280cd944756ac5cce8d"
SOURCES = ("RNS/Stamps.py", "RNS/Link.py")
DEFAULT_OUTPUT = Path("crates/libs/test-support/fixtures/rns_1_6_1_link_request_stamps.json")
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


def outcome(RNS, destination: bytes, public_key: bytes, verifying_key: bytes, required: float) -> dict:
    """The value and check of `Link.validate_request`."""
    stamps = RNS.Stamps
    material = destination + verifying_key
    return {
        "required_fp": stamps.cost_to_fp(required),
        "value_fp": round(stamps.stamp_value(material, public_key) * stamps.COST_FP),
        "valid": bool(stamps.stamp_valid(public_key, required, material)),
    }


def generate(RNS) -> dict:
    from RNS.Cryptography import Ed25519PrivateKey, X25519PrivateKey

    def verifying_key():
        return Ed25519PrivateKey.generate().public_key().public_bytes()

    destination = os.urandom(16)
    stamped_vk = verifying_key()
    stamped_key, _ = RNS.Stamps.generate_stamped_key(material=destination + stamped_vk, stamp_cost=MINED_VALUE)
    plain_vk = verifying_key()
    plain_pub = X25519PrivateKey.generate().public_key().public_bytes()
    cases = [
        ("stamped", destination, stamped_key[1], stamped_vk, (12.5, MINED_VALUE, 5.0)),
        ("other_destination", os.urandom(16), stamped_key[1], stamped_vk, (MINED_VALUE,)),
        ("unstamped", destination, plain_pub, plain_vk, (12.5, 0.0)),
    ]
    return {
        "reference": REFERENCE, "reference_version": "1.6.1", "mined_value": MINED_VALUE,
        "cases": [{"name": name, "destination": dst.hex(), "public_key": pub.hex(), "verifying_key": vk.hex(),
                   "outcomes": [outcome(RNS, dst, pub, vk, cost) for cost in costs]}
                  for name, dst, pub, vk, costs in cases],
    }


def check(RNS, recorded: dict) -> None:
    if recorded["reference"] != REFERENCE:
        raise SystemExit("Link request stamp vectors were made from another reference")
    for case in recorded["cases"]:
        keys = [bytes.fromhex(case[field]) for field in ("destination", "public_key", "verifying_key")]
        for expected in case["outcomes"]:
            got = outcome(RNS, *keys, RNS.Stamps.cost_from_fp(expected["required_fp"]))
            if got != expected:
                raise SystemExit(f"Link request case '{case['name']}' differs: {got} != {expected}")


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
    print("RNS 1.6.1 Link request stamps: pinned Python reference vectors verified")


if __name__ == "__main__":
    main()
