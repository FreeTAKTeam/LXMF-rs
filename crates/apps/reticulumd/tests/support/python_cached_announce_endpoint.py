"""Pinned Python Reticulum endpoint for the issue #780 cached-announce test.

Roles:
  announcer  TCP server with one SINGLE destination; announces once when the
             trigger file appears and records the destination hash, identity
             public key, announce packet hash and announce random hash.
  listener   TCP server with no destinations, so the Rust node's configured
             interface comes up again after a restart without a new announce.
  requester  TCP client to the Rust node; requests a path it has never heard
             and records what the answer carried. A path
             response has its own packet hash (the context byte is hashed), so
             the announce is matched by its signed random hash instead.
"""

import json
import pathlib
import sys
import time

import RNS


def write_config(config_dir, interface):
    pathlib.Path(config_dir).mkdir(parents=True, exist_ok=True)
    pathlib.Path(config_dir, "config").write_text(
        "[reticulum]\n"
        "enable_transport = no\n"
        "share_instance = no\n"
        "\n"
        "[logging]\n"
        "loglevel = 2\n"
        "\n"
        "[interfaces]\n" + interface,
        encoding="ascii",
    )


def server_interface(port):
    return (
        "[[Rust Facing Server]]\n"
        "type = TCPServerInterface\n"
        "enabled = yes\n"
        "listen_ip = 127.0.0.1\n"
        f"listen_port = {port}\n"
    )


def client_interface(port):
    return (
        "[[Rust Transport Node]]\n"
        "type = TCPClientInterface\n"
        "enabled = yes\n"
        "target_host = 127.0.0.1\n"
        f"target_port = {port}\n"
    )


def publish(path, value):
    tmp = pathlib.Path(str(path) + ".tmp")
    tmp.write_text(json.dumps(value), encoding="ascii")
    tmp.replace(path)


def wait_for(path):
    while not pathlib.Path(path).exists():
        time.sleep(0.02)


def announcer(config_dir, port, evidence, trigger):
    write_config(config_dir, server_interface(port))
    RNS.Reticulum(configdir=config_dir)
    identity = RNS.Identity()
    destination = RNS.Destination(
        identity, RNS.Destination.IN, RNS.Destination.SINGLE, "issue780", "cached"
    )
    wait_for(trigger)
    packet = destination.announce(send=False)
    packet.send()
    publish(
        evidence,
        {
            "destination": destination.hash.hex(),
            "public_key": identity.get_public_key().hex(),
            "packet_hash": packet.packet_hash.hex(),
            # No ratchet: public key (64) and name hash (10) precede it.
            "random_hash": packet.data[74:84].hex(),
        },
    )
    while True:
        time.sleep(1)


def listener(config_dir, port, ready):
    write_config(config_dir, server_interface(port))
    RNS.Reticulum(configdir=config_dir)
    publish(ready, {"ready": True})
    while True:
        time.sleep(1)


def requester(config_dir, port, destination_hex, evidence):
    write_config(config_dir, client_interface(port))
    RNS.Reticulum(configdir=config_dir)
    destination = bytes.fromhex(destination_hex)
    deadline = time.time() + 15
    while not any(getattr(i, "online", False) for i in RNS.Transport.interfaces):
        if time.time() > deadline:
            raise SystemExit("requester interface never came online")
        time.sleep(0.05)
    known_before = RNS.Transport.has_path(destination)
    RNS.Transport.request_path(destination)
    deadline = time.time() + 20
    while not RNS.Transport.has_path(destination) and time.time() < deadline:
        time.sleep(0.05)
    entry = RNS.Transport.path_table.get(destination)
    identity = RNS.Identity.recall(destination)
    publish(
        evidence,
        {
            "known_before": known_before,
            "has_path": RNS.Transport.has_path(destination),
            "hops": RNS.Transport.hops_to(destination),
            "random_blobs": [blob.hex() for blob in entry[4]] if entry else [],
            "public_key": identity.get_public_key().hex() if identity else None,
        },
    )


def main():
    role = sys.argv[1]
    if role == "announcer":
        announcer(sys.argv[2], int(sys.argv[3]), sys.argv[4], sys.argv[5])
    elif role == "listener":
        listener(sys.argv[2], int(sys.argv[3]), sys.argv[4])
    elif role == "requester":
        requester(sys.argv[2], int(sys.argv[3]), sys.argv[4], sys.argv[5])
    else:
        raise SystemExit(f"unknown role {role}")


if __name__ == "__main__":
    main()
