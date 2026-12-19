"""Tests for the attached memory-soak collector (no daemon needed)."""
import json
import os
import socket
import sys
import tempfile
import threading
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import resource_soak_663_attach as attach  # noqa: E402

MIB = 1024 * 1024


def metrics_fixture(heap=100 * MIB, estimates=40 * MIB, queue=1 * MIB, high=10):
    tables = {
        "available": True,
        "packet_cache_hashes": 500_000,
        "announce_cache_entries": 20_000,
        "path_entries": 19_000,
        "single_out_destinations": 19_000,
        "peer_crypto": 9_000,
        "packet_cache_current_estimated_bytes": estimates // 2,
        "packet_cache_previous_estimated_bytes": estimates // 4,
        "announce_cache_estimated_bytes": estimates // 8,
        "path_table_estimated_bytes": estimates // 16,
        "single_out_destinations_estimated_bytes": estimates // 16,
        "announce_queue_entries": 10,
        "announce_queue_capacity": 32,
        "announce_queue_estimated_bytes": queue,
    }
    return {
        "meta": {"sdk_version": "0.18.0", "profile": "not copied"},
        "storage": {"write_ops_total": 1},
        "memory": {
            "available": True,
            "process": {"rss_bytes": 300 * MIB, "anon_bytes": 200 * MIB, "swap_bytes": 5 * MIB,
                        "private_dirty_bytes": 190 * MIB, "shared_clean_bytes": 1},
            "cgroup": {
                "memory_current_bytes": 700 * MIB, "memory_swap_current_bytes": 6 * MIB,
                "memory_high_bytes": 768 * MIB, "memory_max_bytes": 1024 * MIB,
                "memory_stat": {"anon": 210 * MIB, "file": 400 * MIB},
                "memory_events": {"high": high, "max": 0, "oom": 0, "oom_kill": 0},
            },
        },
        "providers": {"heap": {"rust_allocated_bytes": heap}, "transport_tables": tables},
    }


def row(hour, heap, estimates, pid=10, high=10, queue=None):
    sample = attach.extract_sample(metrics_fixture(heap, estimates, queue or 0, high))
    if queue is None:
        sample["transport_tables"]["announce_queue_estimated_bytes"] = None
    sample.update({"schema": attach.SAMPLE_SCHEMA, "ok": True, "pid": pid,
                   "unix_time": 1_766_000_000 + hour * 3600, "utc": f"2026-12-18T{hour % 24:02d}:00:00Z"})
    return sample


class ExtractTests(unittest.TestCase):
    def test_keeps_memory_fields_and_drops_the_rest(self):
        sample = attach.extract_sample(metrics_fixture())
        self.assertEqual(sample["rust_allocated_bytes"], 100 * MIB)
        self.assertEqual(sample["sdk_version"], "0.18.0")
        self.assertEqual(sample["process"]["anon_bytes"], 200 * MIB)
        self.assertEqual(sample["cgroup"]["file_bytes"], 400 * MIB)
        self.assertEqual(sample["cgroup"]["memory_events"]["high"], 10)
        self.assertEqual(sample["transport_tables"]["announce_queue_estimated_bytes"], MIB)
        self.assertNotIn("storage", sample)
        self.assertNotIn("profile", json.dumps(sample))

    def test_old_daemon_without_providers_gives_nulls_not_errors(self):
        sample = attach.extract_sample({"memory": {"available": False}})
        self.assertIsNone(sample["rust_allocated_bytes"])
        self.assertEqual(sample["transport_tables"], {})
        self.assertIsNone(attach.estimate_sum(sample))

    def test_estimate_sum_tolerates_busy_announce_queues(self):
        self.assertEqual(attach.estimate_sum(row(0, 100 * MIB, 32 * MIB)), 32 * MIB)
        self.assertEqual(attach.estimate_sum(row(0, 100 * MIB, 32 * MIB, queue=MIB)), 33 * MIB)


class SampleTests(unittest.TestCase):
    def serve_once(self, path, status, body):
        server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        server.bind(path)
        server.listen(1)
        seen = {}

        def handle():
            connection, _ = server.accept()
            with connection:
                seen["request"] = connection.recv(65536).decode()
                payload = body.encode()
                connection.sendall(
                    f"HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n"
                    f"Content-Length: {len(payload)}\r\nConnection: close\r\n\r\n".encode() + payload)
            server.close()

        thread = threading.Thread(target=handle, daemon=True)
        thread.start()
        return thread, seen

    def run_sample(self, directory, status, body, *extra):
        sock = os.path.join(directory, "rpc.sock")
        out = os.path.join(directory, "soak", "samples.jsonl")
        thread, seen = self.serve_once(sock, status, body)
        code = attach.main(["sample", "--unix-socket", sock, "--out", out, "--no-hash-exe",
                            "--timeout", "5", *extra])
        thread.join(5)
        return code, [json.loads(line) for line in Path(out).read_text().splitlines()], seen

    def test_sample_over_unix_socket_appends_one_line(self):
        with tempfile.TemporaryDirectory() as directory:
            os.environ["SOAK_TEST_TOKEN"] = "t0ken"
            try:
                code, rows, seen = self.run_sample(directory, 200, json.dumps(metrics_fixture()),
                                                   "--token-env", "SOAK_TEST_TOKEN", "--label", "droplet")
            finally:
                del os.environ["SOAK_TEST_TOKEN"]
        self.assertEqual(code, 0)
        self.assertTrue(seen["request"].startswith("GET /metrics HTTP/1.1"))
        self.assertIn("Authorization: Bearer t0ken", seen["request"])
        self.assertEqual(len(rows), 1)
        self.assertTrue(rows[0]["ok"])
        self.assertEqual(rows[0]["label"], "droplet")
        self.assertEqual(rows[0]["rust_allocated_bytes"], 100 * MIB)

    def test_http_error_is_recorded_and_fails_the_run(self):
        with tempfile.TemporaryDirectory() as directory:
            code, rows, _ = self.run_sample(directory, 401, '{"error":"unauthorized"}')
        self.assertEqual(code, 1)
        self.assertFalse(rows[0]["ok"])
        self.assertIn("HTTP 401", rows[0]["error"])

    def test_requires_a_source(self):
        with tempfile.TemporaryDirectory() as directory:
            code = attach.main(["sample", "--out", os.path.join(directory, "x.jsonl")])
        self.assertEqual(code, 2)


class ReportTests(unittest.TestCase):
    def test_slope_is_per_hour(self):
        rows = [row(h, (100 + 4 * h) * MIB, 40 * MIB) for h in range(0, 25, 4)]
        self.assertAlmostEqual(attach.slope_per_hour(rows, lambda r: r["rust_allocated_bytes"]) / MIB, 4.0)
        self.assertIsNone(attach.slope_per_hour(rows[:1], lambda r: r["rust_allocated_bytes"]))

    def test_restart_starts_a_new_run(self):
        rows = [row(0, MIB, MIB, pid=1), row(4, MIB, MIB, pid=1), row(8, MIB, MIB, pid=2)]
        self.assertEqual([len(run) for run in attach.split_runs(rows)], [2, 1])

    def test_report_attributes_heap_growth_to_tables(self):
        rows = [row(h, (100 + 4 * h) * MIB, (40 + 2 * h) * MIB, high=10 + h) for h in range(0, 49, 4)]
        text = attach.render_report(rows)
        self.assertIn("+4.00 MiB/h of heap, about 50% of the heap growth", text)
        self.assertIn("high +48", text)
        self.assertNotIn("Over less than 12 h", text)

    def test_short_run_is_flagged_and_flat_heap_reported(self):
        rows = [row(0, 100 * MIB, 40 * MIB), row(1, 100 * MIB, 40 * MIB)]
        text = attach.render_report(rows)
        self.assertIn("the heap did not grow", text)
        self.assertIn("Over less than 12 h", text)

    def test_missing_tables_are_explained(self):
        rows = [row(0, MIB, MIB), row(1, MIB, MIB)]
        for sample in rows:
            sample["transport_tables"] = {}
        self.assertIn("was not published", attach.render_report(rows))

    def test_report_reads_only_its_own_schema(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "s.jsonl"
            path.write_text(json.dumps(row(0, MIB, MIB)) + "\nnot json\n" + json.dumps({"schema": "other"}) + "\n")
            self.assertEqual(len(attach.load_samples(path)), 1)


if __name__ == "__main__":
    unittest.main()
