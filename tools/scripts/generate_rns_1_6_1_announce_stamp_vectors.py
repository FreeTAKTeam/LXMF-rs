#!/usr/bin/env python3
"""Generate RNS 1.6.1 stamped-announce vectors from the pinned Python reference.

Each case is a raw announce packet built by the reference and the outcome of
the reference's own `Identity.validate_announce` at one or more required
stamp costs: the app_data it remembers, the stamp value and the announced
Link request cost. Packets carry fresh keys and randomness, so `--check`
re-validates the recorded packets instead of comparing bytes.
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

REFERENCE = "cff4d03fdbd6bfb63b765280cd944756ac5cce8d"
SOURCES = ("RNS/Stamps.py", "RNS/Identity.py", "RNS/Destination.py")
DEFAULT_OUTPUT = Path("crates/libs/test-support/fixtures/rns_1_6_1_announce_stamps.json")
MINED_VALUE = 6.0  # Mined low so the vectors build quickly; the cost is what varies.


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

    class _Owner:  # Destination registration only asks this.
        is_connected_to_shared_instance = False

    RNS.loglevel = RNS.LOG_CRITICAL
    RNS.Transport.owner = _Owner()
    return RNS


def outcome(RNS, raw: bytes, required: float) -> dict:
    RNS.Identity.known_destinations.clear()
    RNS.Identity.announce_valid_cache.clear()
    RNS.Identity.announce_invalid_cache.clear()
    packet = RNS.Packet(None, raw)
    packet.unpack()
    if not RNS.Identity.validate_announce(packet, required_value=required):
        raise ValueError("reference rejected its own announce")
    entry = RNS.Identity.known_destinations[packet.destination_hash]
    stamps = RNS.Stamps
    value = entry[6] if entry[5] is not None else None
    return {
        "required_fp": stamps.cost_to_fp(required),
        "app_data": (entry[3] or b"").hex(),
        "stamped": entry[5] is not None,
        "value_fp": None if value is None else round(value * stamps.COST_FP),
        "link_cost_fp": None if entry[7] is None else stamps.cost_to_fp(entry[7]),
    }


def build(RNS, name: str, app_data, stamped: bool, link_cost=None) -> bytes:
    RNS.Transport.STAMP_DESTINATIONS = stamped
    RNS.Transport.DESTINATION_VALUE = MINED_VALUE
    destination = RNS.Destination(RNS.Identity(), RNS.Destination.IN, RNS.Destination.SINGLE, "fabric", name)
    destination.set_value(MINED_VALUE)
    if link_cost is not None:
        destination.set_link_cost(link_cost)
    packet = destination.announce(app_data=app_data, send=False)
    packet.pack()
    return packet.raw


def generate(RNS) -> dict:
    ext = RNS.Identity.EXTPAYLOADMARKER
    fake_stamp = bytes(range(1, 15))
    cases = [
        ("stamped_with_app_data", build(RNS, "withdata", b"\x91\xa4test", True, 7.75), (23.5, 6.0, 5.0)),
        ("stamped_without_app_data", build(RNS, "nodata", None, True), (23.5, 6.0)),
        ("unstamped_with_app_data", build(RNS, "legacy", b"\x92\x01\x02", False), (23.5,)),
        ("unstamped_without_app_data", build(RNS, "legacybare", None, False), (23.5,)),
        ("marker_with_reserved_bit", build(RNS, "reserved", b"x" + bytes([ext, 0]) + fake_stamp + bytes([0, 0x85]),
                                          False), (0.0,)),
        ("marker_with_cost_above_cap", build(RNS, "overcap", b"x" + bytes([ext, 0]) + fake_stamp + bytes([1, 100]),
                                            False), (0.0,)),
        ("marker_with_cost_at_cap", build(RNS, "atcap", b"x" + bytes([ext, 0]) + fake_stamp + bytes([0, 100]),
                                         False), (0.0, 23.5)),
        ("forged_stamp", build(RNS, "forged", b"y" + bytes([ext, 7]) + fake_stamp + bytes([128, 3]), False),
         (23.5,)),
        ("short_app_data", build(RNS, "short", bytes([ext, 0]) + fake_stamp + bytes([0]), False), (0.0,)),
    ]
    return {
        "reference": REFERENCE, "reference_version": "1.6.1", "mined_value": MINED_VALUE,
        "cases": [{"name": name, "packet": raw.hex(), "outcomes": [outcome(RNS, raw, cost) for cost in costs]}
                  for name, raw, costs in cases],
    }


def check(RNS, recorded: dict) -> None:
    if recorded["reference"] != REFERENCE:
        raise SystemExit("announce stamp vectors were made from another reference")
    for case in recorded["cases"]:
        raw = bytes.fromhex(case["packet"])
        for expected in case["outcomes"]:
            got = outcome(RNS, raw, RNS.Stamps.cost_from_fp(expected["required_fp"]))
            if got != expected:
                raise SystemExit(f"announce case '{case['name']}' differs: {got} != {expected}")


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
    print("RNS 1.6.1 announce stamps: pinned Python reference vectors verified")


if __name__ == "__main__":
    main()
