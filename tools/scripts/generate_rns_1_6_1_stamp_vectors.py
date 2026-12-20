#!/usr/bin/env python3
"""Generate RNS 1.6.1 network stamp vectors from the pinned Python reference.

The deterministic part (fixed-point costs, targets, digest values and
validity) is reproduced exactly on every run. Stamps and stamped keys found by
the reference miner are random, so `--check` re-validates the recorded ones
with the reference instead of comparing bytes.
"""
import argparse
import hashlib
import json
import random
import subprocess
import sys
from pathlib import Path

REFERENCE = "cff4d03fdbd6bfb63b765280cd944756ac5cce8d"
SOURCE = "RNS/Stamps.py"
DEFAULT_OUTPUT = Path("crates/libs/test-support/fixtures/rns_1_6_1_stamps.json")
SEED = 0x161


def load_reference(reference: Path):
    head = subprocess.check_output(["git", "-C", str(reference), "rev-parse", "HEAD"], text=True).strip()
    if head != REFERENCE:
        raise ValueError(f"expected Reticulum {REFERENCE}, got {head}")
    committed = subprocess.check_output(["git", "-C", str(reference), "show", f"{REFERENCE}:{SOURCE}"])
    if (reference / SOURCE).read_bytes() != committed:
        raise ValueError("reference stamp source differs from the pinned commit")
    sys.path.insert(0, str(reference))
    import RNS  # noqa: E402  (pinned reference on sys.path)
    import RNS.Stamps  # noqa: E402

    RNS.loglevel = RNS.LOG_CRITICAL
    return RNS, hashlib.sha256(committed).hexdigest()


def fp_of(stamps, value) -> int:
    fp = round(value * stamps.COST_FP)
    if fp / stamps.COST_FP != value:
        raise ValueError(f"value {value} is not on the fixed-point grid")
    return fp


def digest_cases(stamps, rng: random.Random) -> list[bytes]:
    digests = [bytes(32), bytes([0xFF] * 32)]
    for lz in range(256):
        top = 1 << (255 - lz)
        digests.append((top | (rng.getrandbits(256) & (top - 1))).to_bytes(32, "big"))
    # Mantissas exactly on, and one below, table entries at several exponents.
    for index in (0, 1, 2, 127, 128, 200, 254, 255):
        for lz in (0, 7, 15, 23, 100, 222):
            shift = 256 - lz - (stamps.MANTISSA_BITS + 1)
            for mantissa in (stamps.TAB[index], stamps.TAB[index] - 1):
                if mantissa.bit_length() != stamps.MANTISSA_BITS + 1:
                    continue
                low = rng.getrandbits(shift) if shift > 0 else 0
                digests.append(((mantissa << shift) | low).to_bytes(32, "big"))
    return digests


def generate(RNS, source_sha256: str) -> dict:
    stamps = RNS.Stamps
    cap = RNS.Transport.STAMP_COST_CAP
    rng = random.Random(SEED)

    costs = []
    for cost in (0, 0.001, 0.00195, 0.001953125, 0.5, 1, 1.5, 7.999, 12.5, 15.8, 23.5, 25, 40,
                 99.998, 99.999, 100, 100.4, 250, -0.001, -1, 1e300, -1e300):
        fp = stamps.cost_to_fp(cost)
        costs.append({"cost": repr(float(cost)), "fp": fp, "bytes": stamps.fp_to_bytes(fp).hex(),
                      "target": stamps.target_from_fp(fp).to_bytes(33, "big").hex()})

    all_targets = hashlib.sha256()
    for fp in range(cap * stamps.COST_FP + 1):
        all_targets.update(stamps.target_from_fp(fp).to_bytes(33, "big"))

    # Digest-level vectors: the reference's own value/validity code, fed raw
    # digests by making full_hash the identity function.
    real_full_hash = RNS.Identity.full_hash
    digests = []
    try:
        RNS.Identity.full_hash = lambda data: data
        for digest in digest_cases(stamps, rng):
            value_fp = fp_of(stamps, stamps.stamp_value(b"", digest))
            probes = sorted({max(0, min(value_fp + delta, cap * stamps.COST_FP)) for delta in (-1, 0, 1)})
            digests.append({
                "digest": digest.hex(),
                "value_fp": value_fp,
                "legacy_value": stamps.stamp_value_legacy(b"", digest),
                "valid": [[fp, stamps.stamp_valid(digest, stamps.cost_from_fp(fp), b"")] for fp in probes],
            })
    finally:
        RNS.Identity.full_hash = real_full_hash

    stamps_found = []
    for name, material, cost in (
        ("announce", bytes(rng.getrandbits(8) for _ in range(16 + 64 + 10)), 8.5),
        ("path_request", bytes(rng.getrandbits(8) for _ in range(32)), 10.25),
        ("integer_cost", bytes(rng.getrandbits(8) for _ in range(32)), 6),
    ):
        stamp, value = stamps.generate_stamp(material, cost, expand_rounds=0, size=RNS.Identity.STAMPLENGTH)
        stamps_found.append({"name": name, "material": material.hex(), "cost_fp": stamps.cost_to_fp(cost),
                             "stamp": stamp.hex(), "value_fp": fp_of(stamps, value)})

    keystamps = []
    material = bytes(rng.getrandbits(8) for _ in range(48))
    keypair, value = stamps.generate_stamped_key(material, 5.5)
    keystamps.append({"name": "link_request", "material": material.hex(), "cost_fp": stamps.cost_to_fp(5.5),
                      "private": keypair[0].hex(), "public": keypair[1].hex(), "value_fp": fp_of(stamps, value)})

    identity = RNS.Identity(value=4)
    identities = [{"public_key": identity.get_public_key().hex(), "value_fp": fp_of(stamps, identity.get_value())}]

    return {
        "reference": REFERENCE, "reference_version": "1.6.1", "source": SOURCE, "source_sha256": source_sha256,
        "constants": {"stamp_length": RNS.Identity.STAMPLENGTH, "cost_fp_bits": stamps.COST_FP_BITS,
                      "mantissa_bits": stamps.MANTISSA_BITS, "stamp_cost_cap": cap,
                      "link_cost_cap": RNS.Transport.LINK_COST_CAP, "tab_digest": stamps.TAB_DIGEST,
                      "prm_digest": stamps.PRM_DIGEST,
                      "destination_cost_fp": stamps.cost_to_fp(RNS.Transport.DESTINATION_COST),
                      "destination_value_fp": stamps.cost_to_fp(RNS.Transport.DESTINATION_VALUE),
                      "pr_cost_fp": stamps.cost_to_fp(RNS.Transport.PR_COST),
                      "pr_value_fp": stamps.cost_to_fp(RNS.Transport.PR_VALUE),
                      "lr_cost_fp": stamps.cost_to_fp(RNS.Transport.LR_COST)},
        "costs": costs, "all_targets_sha256": all_targets.hexdigest(), "digests": digests,
        "stamps": stamps_found, "keystamps": keystamps, "identities": identities,
    }


def check(RNS, source_sha256: str, recorded: dict) -> None:
    fresh = generate(RNS, source_sha256)
    for key in ("reference", "source_sha256", "constants", "costs", "all_targets_sha256", "digests"):
        if fresh[key] != recorded[key]:
            raise SystemExit(f"stamp vectors differ in '{key}'; regenerate and review")
    stamps = RNS.Stamps
    for case in recorded["stamps"]:
        material, stamp = bytes.fromhex(case["material"]), bytes.fromhex(case["stamp"])
        if not stamps.stamp_valid(stamp, stamps.cost_from_fp(case["cost_fp"]), material):
            raise SystemExit(f"recorded stamp '{case['name']}' no longer validates")
        if fp_of(stamps, stamps.stamp_value(material, stamp)) != case["value_fp"]:
            raise SystemExit(f"recorded stamp '{case['name']}' changed value")
    for case in recorded["keystamps"]:
        material, public = bytes.fromhex(case["material"]), bytes.fromhex(case["public"])
        if not stamps.stamp_valid(public, stamps.cost_from_fp(case["cost_fp"]), material):
            raise SystemExit(f"recorded stamped key '{case['name']}' no longer validates")
    for case in recorded["identities"]:
        public = bytes.fromhex(case["public_key"])
        if fp_of(stamps, stamps.stamp_value(public[32:], public[:32])) != case["value_fp"]:
            raise SystemExit("recorded identity value changed")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    RNS, source_sha256 = load_reference(args.reference.resolve())
    if args.check:
        check(RNS, source_sha256, json.loads(args.output.read_text()))
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(generate(RNS, source_sha256), indent=1) + "\n")
    print("RNS 1.6.1 stamps: pinned Python reference vectors verified")


if __name__ == "__main__":
    main()
