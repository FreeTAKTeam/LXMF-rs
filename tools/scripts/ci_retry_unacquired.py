#!/usr/bin/env python3
"""Re-run a CI run whose only problem is a job GitHub never gave a runner.

GitHub cancels a hosted job that waits about 15 minutes without a runner, which
fails `CI required` although nothing ran. Only that case is re-run: a job that
failed, was cancelled by a newer push or ran at all leaves the run as it is.
"""
import json
import os
import subprocess
import sys

UNACQUIRED = "was not acquired by Runner"
# Jobs that only report on the others, so they fail along with an unacquired one.
AGGREGATE_JOBS = {"CI required"}
PASSED = {"success", "skipped", "neutral"}
MAX_ATTEMPTS = 8


def unacquired(job, annotations):
    return (
        job["conclusion"] == "cancelled"
        and not job.get("runner_name")
        and not job.get("steps")
        and any(UNACQUIRED in (note.get("message") or "") for note in annotations)
    )


def decide(run, jobs, annotations, head):
    """Return (re-run?, reason). `annotations` maps a job id to its annotations."""
    if run["status"] != "completed":
        return False, "the run is not completed"
    if run["head_sha"] != head:
        # Same concurrency group: re-running an old commit would cancel the new one.
        return False, "the branch has moved past this run"
    waiting, failed = [], []
    for job in jobs:
        if job["conclusion"] in PASSED or job["name"] in AGGREGATE_JOBS:
            continue
        target = waiting if unacquired(job, annotations.get(job["id"], [])) else failed
        target.append(job["name"])
    if failed:
        return False, "needs a look, not a retry: " + ", ".join(sorted(failed))
    if not waiting:
        return False, "no job was left without a runner"
    names = ", ".join(sorted(waiting))
    if run["run_attempt"] >= MAX_ATTEMPTS:
        return False, f"still no runner after {MAX_ATTEMPTS} attempts: {names}"
    return True, "no runner was assigned to: " + names


def api(path, *args):
    result = subprocess.run(
        ["gh", "api", *args, path], check=True, capture_output=True, text=True
    )
    return json.loads(result.stdout) if result.stdout.strip() else None


def branch_head(run):
    repository = (run.get("head_repository") or {}).get("full_name")
    if not repository:
        return None
    result = subprocess.run(
        ["git", "ls-remote", f"https://github.com/{repository}",
         f"refs/heads/{run['head_branch']}"],
        check=True, capture_output=True, text=True,
    )
    return result.stdout.split("\t", 1)[0] or None


def all_jobs(base):
    jobs, page = [], 1
    while True:
        batch = api(f"{base}/jobs?per_page=100&page={page}")["jobs"]
        jobs += batch
        if len(batch) < 100:
            return jobs
        page += 1


def main():
    repository, run_id = os.environ["GITHUB_REPOSITORY"], int(os.environ["RUN_ID"])
    base = f"repos/{repository}/actions/runs/{run_id}"
    run, jobs = api(base), all_jobs(base)
    annotations = {
        job["id"]: api(f"repos/{repository}/check-runs/{job['id']}/annotations")
        for job in jobs if job["conclusion"] == "cancelled"
    }
    retry, reason = decide(run, jobs, annotations, branch_head(run))
    line = f"Run {run_id} attempt {run['run_attempt']}: {'re-running' if retry else 'left as is'}, {reason}"
    print(line)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
            summary.write(line + "\n")
    if retry:
        api(f"{base}/rerun-failed-jobs", "-X", "POST")
    return 0


if __name__ == "__main__":
    sys.exit(main())
