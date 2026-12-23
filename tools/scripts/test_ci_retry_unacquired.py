"""Only a job GitHub never started may be retried without a person looking."""
import copy
from pathlib import Path
import re
import unittest

from ci_retry_unacquired import MAX_ATTEMPTS, decide

ROOT = Path(__file__).resolve().parents[2]
NO_RUNNER = [
    {"message": "The job was not acquired by Runner of type hosted even after multiple attempts"},
    {"message": "Due to capacity constraints, jobs targeting macOS arm64 runners may wait."},
]


class RetryTests(unittest.TestCase):
    def setUp(self):
        self.run_ = {"status": "completed", "head_sha": "abc", "run_attempt": 1}
        self.jobs = [
            {"id": 1, "name": "quality", "conclusion": "success", "runner_name": "r1", "steps": [{}]},
            {"id": 2, "name": "macOS tests", "conclusion": "cancelled", "runner_name": "", "steps": []},
            {"id": 3, "name": "CI required", "conclusion": "failure", "runner_name": "r2", "steps": [{}]},
            {"id": 4, "name": "contracts", "conclusion": "skipped", "runner_name": None, "steps": []},
        ]
        self.notes = {2: NO_RUNNER}

    def decide(self, head="abc"):
        return decide(self.run_, self.jobs, self.notes, head)

    def test_job_without_a_runner_is_retried(self):
        self.assertEqual(self.decide(), (True, "no runner was assigned to: macOS tests"))

    def test_real_failure_is_never_retried(self):
        for conclusion in ["failure", "timed_out", "cancelled", "startup_failure", None]:
            with self.subTest(conclusion=conclusion):
                jobs = copy.deepcopy(self.jobs)
                jobs[0]["conclusion"] = conclusion
                self.assertFalse(decide(self.run_, jobs, self.notes, "abc")[0])

    def test_job_that_started_or_was_superseded_is_not_retried(self):
        self.notes = {2: [{"message": "Canceling since a higher priority waiting request exists"}]}
        self.assertFalse(self.decide()[0])
        self.notes = {2: NO_RUNNER}
        self.jobs[1]["steps"] = [{"name": "Set up job"}]
        self.assertFalse(self.decide()[0])

    def test_failed_gate_alone_is_not_retried(self):
        self.jobs[1]["conclusion"] = "success"
        self.assertFalse(self.decide()[0])

    def test_superseded_commit_is_not_retried(self):
        for head in ["def", None]:
            self.assertFalse(self.decide(head)[0])

    def test_attempts_are_bounded(self):
        self.run_["run_attempt"] = MAX_ATTEMPTS - 1
        self.assertTrue(self.decide()[0])
        self.run_["run_attempt"] = MAX_ATTEMPTS
        self.assertFalse(self.decide()[0])

    def test_workflow_runs_trusted_code_for_the_ci_workflow(self):
        text = (ROOT / ".github/workflows/ci-retry-unacquired.yml").read_text()
        name = re.search(r"^name: (.+)$", (ROOT / ".github/workflows/ci.yml").read_text(), re.M).group(1)
        self.assertIn(f"workflows: [{name}]", text)
        self.assertIn("ref: ${{ github.event.repository.default_branch }}", text)
        self.assertNotIn("pull_request_target", text)
        self.assertNotIn("${{", text.split("run: ", 1)[1])


if __name__ == "__main__":
    unittest.main()
