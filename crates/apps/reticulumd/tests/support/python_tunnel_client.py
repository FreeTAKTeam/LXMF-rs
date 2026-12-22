"""Python RNS TCP client for the tunnel synthesis interop test.

Connects to the Rust listener, waits for the tunnel synthesis exchange and
prints what the Python side learned as one JSON line.
"""

import json
import sys
import time

import RNS

config_dir, timeout = sys.argv[1], float(sys.argv[2])
reticulum = RNS.Reticulum(configdir=config_dir, loglevel=RNS.LOG_ERROR)
interface = next(i for i in RNS.Transport.interfaces if i.__class__.__name__ == "TCPClientInterface")
extended = hasattr(interface, "remote_impl")

deadline = time.time() + timeout
while time.time() < deadline:
    if not extended or interface.remote_impl is not None:
        break
    time.sleep(0.1)
if not extended:
    time.sleep(2)

print(json.dumps({
    "version": RNS.__version__ if hasattr(RNS, "__version__") else None,
    "extended": extended,
    "remote_impl": getattr(interface, "remote_impl", None),
    "remote_vers": list(getattr(interface, "remote_vers", None) or []),
    "remote_is_tn": getattr(interface, "remote_is_tn", None),
    "remote_dst_cost": getattr(interface, "remote_dst_cost", None),
    "remote_pr_cost": getattr(interface, "remote_pr_cost", None),
    "synthesis_emitted": getattr(interface, "synthesis_emitted", None),
}), flush=True)
