#!/usr/bin/env python3
"""Tests for independent interoperability evidence status semantics."""

from __future__ import annotations

import unittest
from unittest import mock

from independent_interop_support import Evidence, free_port, render_markdown


class FreePortTests(unittest.TestCase):
    def test_a_port_the_system_offers_again_is_not_picked_twice(self) -> None:
        with (
            mock.patch("independent_interop_support._picked_ports", set()),
            mock.patch("independent_interop_support.socket.socket") as opened,
        ):
            listener = opened.return_value.__enter__.return_value
            listener.getsockname.side_effect = [
                ("127.0.0.1", port) for port in (40001, 40002, 40001, 40003)
            ]
            self.assertEqual([free_port() for _ in range(3)], [40001, 40002, 40003])


class EvidenceTests(unittest.TestCase):
    def test_protocol_failure_records_owner_and_classification(self) -> None:
        evidence = Evidence({})

        def fail() -> None:
            raise AssertionError("wire mismatch")

        evidence.run(
            "packet",
            "left -> right",
            fail,
            failure_owner="peer",
            classification="peer_divergence",
            normative_reference="Python control PASS",
        )

        row = evidence.report()["scenarios"][0]
        self.assertEqual(row["status"], "FAIL")
        self.assertEqual(row["failure_owner"], "peer")
        self.assertEqual(row["classification"], "peer_divergence")
        self.assertEqual(row["normative_reference"], "Python control PASS")

    def test_blocked_is_not_reported_as_protocol_failure(self) -> None:
        evidence = Evidence({})
        evidence.record(
            "resource",
            "left -> right",
            "BLOCKED",
            "peer failed to build",
            classification="external_dependency",
        )

        report = evidence.report()
        self.assertEqual(report["summary"]["status"], "BLOCKED")
        self.assertEqual(report["summary"]["counts"], {"BLOCKED": 1})

    def test_unsupported_does_not_override_passing_supported_subset(self) -> None:
        metadata = {
            "peer": {"implementation": "peer", "version": "1", "revision": "abc"},
            "lxmf_rs": {"revision": "def"},
            "rns_reference": {"version": "1.4.2", "revision": "ghi"},
        }
        evidence = Evidence(metadata)
        evidence.run("announce", "bidirectional", lambda: {"verified": True})
        evidence.record(
            "channel",
            "bidirectional",
            "UNSUPPORTED",
            "peer surface unavailable",
            classification="peer_surface_unavailable",
        )

        report = evidence.report()
        self.assertEqual(report["summary"]["status"], "PASS")
        markdown = render_markdown(report)
        self.assertIn("UNSUPPORTED", markdown)
        self.assertIn("peer_surface_unavailable", markdown)


if __name__ == "__main__":
    unittest.main()
